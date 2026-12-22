//! What the Retro pages read: the start page, the conversation and the outcome.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use bauherr_core::insights::range::{Range, compare_versions};
use bauherr_core::retro::prompt::{MessageRole, proposals_of};
use bauherr_core::retro::schema::{Counts, Opening, Outcome, Proposal, RetroError, RetroState};
use bauherr_core::views::iso::iso;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::history::{product_source, ticket_titles};
use super::opening::range_preview;
use super::outcome::build_outcome;
use super::range::{RangeParams, range_from_params, range_of};
use super::store::{Retro, load_retro, messages_of, retros_of_product};
use super::{Result, Who};
use crate::state::AppState;
use crate::views::memory_products::{MemoryProduct, memory_products};

const TAGS_SHOWN: usize = 6;

/// A Retro as the start page shows the last one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetroRow {
    pub id: i64,
    pub workspace: i64,
    pub product: i64,
    pub from: String,
    pub to: String,
    pub label: String,
    #[ts(type = "import(\"../types/shared\").RetroState")]
    pub state: RetroState,
    pub agreed: Vec<String>,
    #[ts(type = "import(\"../types/shared\").Opening | null")]
    pub opening: Option<Opening>,
    #[ts(type = "import(\"../types/shared\").Outcome | null")]
    pub outcome: Option<Outcome>,
    pub created_by: String,
    pub at: String,
}

impl From<Retro> for RetroRow {
    fn from(retro: Retro) -> Self {
        Self {
            id: retro.id,
            workspace: retro.workspace,
            product: retro.product,
            from: iso(&retro.from),
            to: iso(&retro.to),
            label: retro.label,
            state: retro.state,
            agreed: retro.agreed,
            opening: retro.opening,
            outcome: retro.outcome,
            created_by: retro.created_by,
            at: iso(&retro.at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DateRange {
    pub from: String,
    pub to: String,
}

/// The page that starts a Retro.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetroStartView {
    pub products: Vec<MemoryProduct>,
    pub product: MemoryProduct,
    pub last: Option<RetroRow>,
    pub tags: Vec<String>,
    pub since: Option<String>,
    pub range: Option<DateRange>,
    #[ts(type = "{ accepted: number, runs: number, questions: number } | null")]
    pub preview: Option<Counts>,
}

/// `GET /api/retros/start`: every value is the text of the query.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct RetroStartQuery {
    pub product: Option<String>,
    pub range: Option<String>,
    pub tag: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub since: Option<String>,
}

fn looks_released(tag: &str) -> bool {
    let mut rest = tag.strip_prefix('v').unwrap_or(tag);
    for dotted in [true, true, false] {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        rest = &rest[digits..];
        if dotted {
            match rest.strip_prefix('.') {
                Some(next) => rest = next,
                None => return false,
            }
        }
    }
    true
}

/// The newest release tags of the Product's repository; none when the repository cannot be read or a tag
/// does not sort.
async fn tags_of(state: &AppState, workspace: i64, product: i64) -> Vec<String> {
    let Ok(Some((repo, connection))) = product_source(&state.pool, workspace, product).await else {
        return Vec::new();
    };
    let Ok(forge) = state.forges.forge(connection).await else {
        return Vec::new();
    };
    let Ok(all) = forge.list_tags(&repo).await else {
        return Vec::new();
    };
    let mut tags: Vec<String> = all.into_iter().filter(|tag| looks_released(tag)).collect();
    if tags.len() > 1 && tags.iter().any(|tag| compare_versions(tag, tag).is_err()) {
        return Vec::new();
    }
    tags.sort_by(|a, b| compare_versions(b, a).unwrap_or(Ordering::Equal));
    tags.truncate(TAGS_SHOWN);
    tags
}

/// The start page: the Products with a repository, the one asked for (the first by default), its last
/// Retro and release tags, and what the range chosen would hold. `None` when no Product has a repository.
pub async fn retro_start_view(
    state: &AppState,
    who: &Who,
    query: &RetroStartQuery,
) -> Result<Option<RetroStartView>> {
    let products: Vec<MemoryProduct> = memory_products(&state.pool, who.workspace)
        .await?
        .into_iter()
        .filter(|product| product.repo.is_some())
        .collect();
    let asked = query.product.as_deref();
    let Some(product) = products
        .iter()
        .find(|product| Some(product.id.to_string().as_str()) == asked)
        .or_else(|| products.first())
        .cloned()
    else {
        return Ok(None);
    };
    let last = retros_of_product(&state.pool, who.workspace, product.id)
        .await?
        .into_iter()
        .next();
    let tags = tags_of(state, who.workspace, product.id).await;
    let since = last
        .as_ref()
        .map(|last| last.to.format("%Y-%m-%d").to_string());
    let now = state.clock.now();
    let choice = range_from_params(
        &RangeParams {
            range: query.range.as_deref().unwrap_or("last"),
            tag: query
                .tag
                .as_deref()
                .or_else(|| tags.first().map(String::as_str))
                .unwrap_or(""),
            from: query.from.as_deref().unwrap_or(""),
            to: query.to.as_deref().unwrap_or(""),
            since: since.as_deref().unwrap_or(""),
        },
        now,
    );
    let range: Option<Range> = match choice {
        Some(choice) => range_of(state, who.workspace, product.id, &choice.input, now)
            .await
            .ok(),
        None => None,
    };
    let preview = match range {
        Some(range) => {
            let mut conn = state.pool.acquire().await?;
            Some(range_preview(&mut conn, who.workspace, product.id, range).await?)
        }
        None => None,
    };
    Ok(Some(RetroStartView {
        products,
        product,
        last: last.map(Into::into),
        tags,
        since,
        range: range.map(|range| DateRange {
            from: iso(&range.from),
            to: iso(&range.to),
        }),
        preview,
    }))
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetroEntry {
    pub id: String,
    #[ts(type = "\"assistant\" | \"owner\"")]
    pub role: MessageRole,
    pub body: String,
    #[ts(type = "import(\"../types/shared\").Proposal[]")]
    pub proposals: Vec<Proposal>,
    #[ts(type = "import(\"../types/shared\").Opening | null")]
    pub opening: Option<Opening>,
}

/// The conversation page. `opening` is the figures the Retro opened with.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetroView {
    pub id: i64,
    pub label: String,
    #[ts(type = "import(\"../types/shared\").RetroState")]
    pub state: RetroState,
    pub agreed: Vec<String>,
    pub entries: Vec<RetroEntry>,
    pub titles: BTreeMap<String, String>,
    #[ts(type = "import(\"../types/shared\").Proposal[]")]
    pub agreed_proposals: Vec<Proposal>,
    #[ts(type = "import(\"../types/shared\").Opening")]
    pub opening: Opening,
}

/// The Retro with its messages, the proposals agreed so far and the titles of the tickets they cite.
pub async fn retro_view(state: &AppState, who: &Who, id: i64) -> Result<RetroView> {
    let not_found = || RetroError::NotFound("This Retro does not exist.".to_owned());
    let retro = load_retro(&state.pool, who.workspace, id)
        .await?
        .ok_or_else(not_found)?;
    let opening = retro.opening.clone().ok_or_else(not_found)?;
    let messages = messages_of(&state.pool, retro.id).await?;
    let known = proposals_of(&messages);
    let evidence: Vec<i64> = known
        .values()
        .flat_map(|proposal| proposal.evidence.clone())
        .collect();
    let titles = ticket_titles(&state.pool, &evidence).await?;
    let agreed_proposals = retro
        .agreed
        .iter()
        .filter_map(|id| known.get(id).cloned())
        .collect();
    let entries = messages
        .into_iter()
        .enumerate()
        .map(|(index, message)| RetroEntry {
            id: message.id.to_string(),
            role: message.role,
            body: message.body,
            proposals: message
                .parts
                .map(|parts| parts.proposals)
                .unwrap_or_default(),
            opening: (index == 0).then(|| opening.clone()),
        })
        .collect();
    Ok(RetroView {
        id: retro.id,
        label: retro.label,
        state: retro.state,
        agreed: retro.agreed,
        entries,
        titles: titles
            .into_iter()
            .map(|(id, title)| (id.to_string(), title))
            .collect(),
        agreed_proposals,
        opening,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Repos {
    pub product: String,
    pub factory: String,
}

/// The outcome page.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetroOutcomeView {
    pub id: i64,
    pub label: String,
    pub applied: bool,
    #[ts(type = "import(\"../types/shared\").Outcome")]
    pub outcome: Outcome,
    pub repos: Repos,
    pub day: String,
}

/// The outcome of the Retro, built and stored first when there is none yet.
pub async fn retro_outcome_view(state: &AppState, who: &Who, id: i64) -> Result<RetroOutcomeView> {
    let retro = load_retro(&state.pool, who.workspace, id)
        .await?
        .ok_or_else(|| RetroError::NotFound("This Retro does not exist.".to_owned()))?;
    let outcome = match retro.outcome.clone() {
        Some(outcome) => outcome,
        None => build_outcome(&state.pool, who, retro.id).await?,
    };
    let repo = memory_products(&state.pool, who.workspace)
        .await?
        .into_iter()
        .find(|product| product.id == retro.product)
        .and_then(|product| product.repo);
    Ok(RetroOutcomeView {
        id: retro.id,
        label: retro.label,
        applied: retro.state == RetroState::Applied,
        outcome,
        repos: Repos {
            product: repo.unwrap_or_default(),
            factory: state.config.factory_repo.clone(),
        },
        day: state.clock.now().format("%Y-%m-%d").to_string(),
    })
}
