use bauherr_core::readiness::{highest_version, is_release};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};
use ts_rs::TS;

use super::merged::{MergedTicket, merged_tickets};
use super::notes_store::{StoredNotes, UNRELEASED, read_notes};
use super::run_store::unfinished_versions;
use super::state::{ReleaseState, Staging, Version};
use crate::readiness::{LastCheck, load_last_check};

/// A released version and how many Tickets were merged for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PastVersion {
    pub tag: String,
    pub at: Option<String>,
    pub changes: usize,
    pub notes: Option<String>,
    pub url: Option<String>,
}

/// The Tickets merged since the last release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "ReadyView")]
pub struct Ready {
    /// The last release; `None` when the repository has none.
    pub since: Option<String>,
    pub tickets: Vec<MergedTicket>,
    pub visible: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub ready: Ready,
    /// Newest first.
    pub past: Vec<PastVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow, TS)]
#[ts(export, rename = "ReleaseProductRef")]
pub struct ProductRef {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ProductionView {
    pub sha: String,
    pub tag: Option<String>,
    pub at: Option<String>,
    pub url: Option<String>,
}

/// The releases page of one Product of a Workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ReleasesView {
    pub products: Vec<ProductRef>,
    pub product: Option<ProductRef>,
    pub production: Option<ProductionView>,
    pub staging: Option<Staging>,
    /// `None` until the repository was read.
    pub ready: Option<Ready>,
    pub past: Vec<PastVersion>,
    pub notes: Option<StoredNotes>,
    pub check: Option<LastCheck>,
}

fn time_of(iso: Option<&str>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(iso?)
        .ok()
        .map(|at| at.to_utc())
}

/// Sorts the merged Tickets into the released versions and what was merged since the last one. A version
/// in `unfinished` does not count as released.
pub fn partition(
    state: &ReleaseState,
    merged: &[MergedTicket],
    unfinished: &[String],
) -> Partition {
    let releases: Vec<&Version> = state
        .versions
        .iter()
        .filter(|version| is_release(&version.tag) && !unfinished.contains(&version.tag))
        .collect();
    let tags: Vec<String> = releases.iter().map(|version| version.tag.clone()).collect();
    let last = highest_version(&tags);
    let last_at = releases
        .iter()
        .find(|version| Some(&version.tag) == last.as_ref())
        .and_then(|version| time_of(version.at.as_deref()));
    let mut ascending = releases;
    ascending.sort_by_key(|version| time_of(version.at.as_deref()));
    let merged_at = |ticket: &MergedTicket| time_of(Some(&ticket.merged_at));
    let mut past: Vec<PastVersion> = ascending
        .iter()
        .enumerate()
        .map(|(index, version)| {
            let from = match index.checked_sub(1) {
                None => time_of(state.older_at.as_deref()),
                Some(before) => time_of(ascending[before].at.as_deref()),
            };
            let to = time_of(version.at.as_deref());
            PastVersion {
                tag: version.tag.clone(),
                at: version.at.clone(),
                changes: merged
                    .iter()
                    .filter(|ticket| merged_at(ticket) > from && merged_at(ticket) <= to)
                    .count(),
                notes: (!version.notes.trim().is_empty()).then(|| version.notes.clone()),
                url: version.url.clone(),
            }
        })
        .collect();
    past.reverse();
    let tickets: Vec<MergedTicket> = merged
        .iter()
        .filter(|ticket| merged_at(ticket) > last_at)
        .cloned()
        .collect();
    Partition {
        ready: Ready {
            since: last,
            visible: tickets.iter().filter(|ticket| ticket.visible).count(),
            tickets,
        },
        past,
    }
}

#[derive(FromRow)]
pub(super) struct Source {
    pub id: i64,
    pub release_state: Option<Json<ReleaseState>>,
    pub facts_at: Option<DateTime<Utc>>,
}

/// The first ticket source of the Product: the one a release is made from.
pub(super) async fn source_of(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Option<Source>> {
    sqlx::query_as(
        "SELECT id, release_state, facts_at FROM ticket_sources \
         WHERE product_id = $1 AND workspace_id = $2 ORDER BY id LIMIT 1",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(db)
    .await
}

fn production_of(state: &ReleaseState) -> Option<ProductionView> {
    let production = state.production.as_ref()?;
    let tagged = production
        .tag
        .as_ref()
        .and_then(|tag| state.versions.iter().find(|version| &version.tag == tag));
    Some(ProductionView {
        sha: production.sha.clone(),
        tag: production.tag.clone(),
        at: tagged.and_then(|version| version.at.clone()),
        url: tagged.and_then(|version| version.url.clone()),
    })
}

/// The releases page from what is stored: no forge is called. `product` chooses the Product; the first by
/// name stands in when it is not one of the Workspace.
pub async fn releases_page(
    conn: &mut PgConnection,
    workspace: i64,
    product: Option<i64>,
) -> sqlx::Result<ReleasesView> {
    let products: Vec<ProductRef> =
        sqlx::query_as("SELECT id, name FROM products WHERE workspace_id = $1 ORDER BY name, id")
            .bind(workspace)
            .fetch_all(&mut *conn)
            .await?;
    let chosen = products
        .iter()
        .find(|entry| Some(entry.id) == product)
        .or(products.first())
        .cloned();
    let mut view = ReleasesView {
        products,
        product: chosen,
        production: None,
        staging: None,
        ready: None,
        past: Vec::new(),
        notes: None,
        check: None,
    };
    let Some(product) = view.product.as_ref().map(|chosen| chosen.id) else {
        return Ok(view);
    };
    let Some(source) = source_of(&mut *conn, workspace, product).await? else {
        return Ok(view);
    };
    view.check = load_last_check(&mut *conn, source.id)
        .await?
        .or(source.facts_at.as_ref().map(|at| LastCheck {
            at: iso(at),
            error: None,
        }));
    let Some(Json(state)) = source.release_state else {
        return Ok(view);
    };
    let unfinished = unfinished_versions(&mut *conn, product).await?;
    let merged = merged_tickets(&mut *conn, source.id).await?;
    let Partition { ready, past } = partition(&state, &merged, &unfinished);
    view.notes = read_notes(&mut *conn, product, UNRELEASED).await?;
    view.production = production_of(&state);
    view.staging = state.staging;
    view.ready = Some(ready);
    view.past = past;
    Ok(view)
}
