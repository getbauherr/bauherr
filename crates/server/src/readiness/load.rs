use bauherr_core::readiness::{
    BranchProtection, Executor, ReadinessFacts, ReleaseFacts, ReleaseMode, RepositoryFacts,
    RiskSuggestion, WaitingTicket,
};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

use super::not_started::{NotStartedFilter, load_not_started, recent_pulls};
use super::suggest::SUGGESTIONS_KEY;

/// Which Product's facts, as of when.
#[derive(Debug, Clone, Copy)]
pub struct FactsFilter {
    pub workspace: i64,
    pub product: i64,
    pub now: DateTime<Utc>,
}

/// The facts the checks read, with when the repository was last read and which repository it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub facts: ReadinessFacts,
    pub checked_at: Option<String>,
    pub repo: Option<String>,
}

#[derive(FromRow)]
struct ProductRow {
    required_checks: Option<String>,
    risk_areas: Json<Vec<String>>,
    executor: String,
    release_mode: String,
}

#[derive(FromRow)]
struct SourceRow {
    repo: String,
    branch_protected: Option<String>,
    has_agents_file: Option<bool>,
    agents_file: Option<String>,
    issue_form_count: Option<i32>,
    facts_at: Option<DateTime<Utc>>,
    release_facts: Option<Json<ReleaseFacts>>,
    risk_suggestions: Option<Json<Vec<RiskSuggestion>>>,
}

fn names_in(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in text
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

fn repository_of(source: &SourceRow) -> Option<RepositoryFacts> {
    let has_agents_file = source.has_agents_file?;
    source.facts_at?;
    Some(RepositoryFacts {
        branch_protected: source
            .branch_protected
            .as_deref()
            .and_then(BranchProtection::from_word)
            .unwrap_or(BranchProtection::Unknown),
        has_agents_file,
        agents_file: source.agents_file.clone(),
        issue_form_count: i64::from(source.issue_form_count.unwrap_or(0)),
        risk_suggestions: source
            .risk_suggestions
            .as_ref()
            .map(|suggestions| suggestions.0.clone()),
    })
}

async fn roles_seen(conn: &mut PgConnection, filter: &FactsFilter) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT role FROM agent_sessions WHERE workspace_id = $1 AND last_seen_at >= $2",
    )
    .bind(filter.workspace)
    .bind(filter.now - TimeDelta::days(1))
    .fetch_all(conn)
    .await
}

async fn product_of(
    conn: &mut PgConnection,
    filter: &FactsFilter,
) -> sqlx::Result<Option<ProductRow>> {
    sqlx::query_as(
        "SELECT required_checks, risk_areas, executor, release_mode FROM products \
         WHERE id = $1 AND workspace_id = $2",
    )
    .bind(filter.product)
    .bind(filter.workspace)
    .fetch_optional(conn)
    .await
}

async fn source_of(
    conn: &mut PgConnection,
    filter: &FactsFilter,
) -> sqlx::Result<Option<SourceRow>> {
    sqlx::query_as(
        "SELECT s.repo, s.branch_protected, s.has_agents_file, s.agents_file, s.issue_form_count, s.facts_at, \
           s.release_facts, \
           (SELECT st.value FROM instance_state st WHERE st.key = $3 || s.id::text) AS risk_suggestions \
         FROM ticket_sources s WHERE s.product_id = $1 AND s.workspace_id = $2 ORDER BY s.id LIMIT 1",
    )
    .bind(filter.product)
    .bind(filter.workspace)
    .bind(SUGGESTIONS_KEY)
    .fetch_optional(conn)
    .await
}

/// The facts the readiness checks of a Product read; `None` when the Product is not in the Workspace.
pub async fn load_facts(
    conn: &mut PgConnection,
    filter: &FactsFilter,
) -> sqlx::Result<Option<Loaded>> {
    let Some(product) = product_of(conn, filter).await? else {
        return Ok(None);
    };
    let source = source_of(conn, filter).await?;
    let waiting = load_not_started(
        conn,
        &NotStartedFilter {
            workspace: filter.workspace,
            now: filter.now,
            product: Some(filter.product),
            record: None,
        },
    )
    .await?;
    let pulls = recent_pulls(conn, filter.product).await?;
    let roles_seen = roles_seen(conn, filter).await?;
    let facts = ReadinessFacts {
        required_checks: names_in(product.required_checks.as_deref().unwrap_or("")),
        risk_areas: product.risk_areas.0,
        pulls,
        repository: source.as_ref().and_then(repository_of),
        executor: if product.executor == "runner" {
            Executor::Runner
        } else {
            Executor::Session
        },
        roles_seen,
        waiting: waiting
            .into_iter()
            .map(|entry| WaitingTicket {
                record_id: entry.record_id,
                number: entry.number,
                waited_minutes: entry.waited_minutes,
            })
            .collect(),
        release_mode: if product.release_mode == "direct" {
            ReleaseMode::Direct
        } else {
            ReleaseMode::Factory
        },
        release: source
            .as_ref()
            .and_then(|found| found.release_facts.as_ref())
            .map(|facts| facts.0.clone()),
    };
    Ok(Some(Loaded {
        facts,
        checked_at: source
            .as_ref()
            .and_then(|found| found.facts_at.as_ref())
            .map(iso),
        repo: source.map(|found| found.repo),
    }))
}
