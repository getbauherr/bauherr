//! The connect wizard's first look at a Product: what its repository holds and what the factory would do.

use bauherr_core::intake::Action;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use crate::intake::{ClassifyFilter, classified_in, load_adoptions};
use bauherr_core::views::iso::iso;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IssueCounts {
    pub open: i64,
    pub ready_for_brief: i64,
    pub needing_information: i64,
    pub closed_as_duplicate: i64,
    pub without_activity_for_a_year: i64,
    pub held_for_outside_author: i64,
    pub assigned_to_person: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullCounts {
    pub open: i64,
    pub closing_an_issue: i64,
    pub not_closing_an_issue: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryFacts {
    pub repo: String,
    pub default_branch: Option<String>,
    #[ts(type = "\"yes\" | \"no\" | \"unknown\" | null")]
    pub branch_protected: Option<String>,
    pub required_checks_on_forge: Vec<String>,
    pub has_agents_file: Option<bool>,
    pub issue_forms: Option<i64>,
    pub read_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryLook {
    pub required_checks: Vec<String>,
    pub sync_completed: bool,
    pub issues_mirrored: i64,
    pub pull_requests_mirrored: i64,
    pub suggest_forge_checks: bool,
    pub repositories: Vec<RepositoryFacts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FirstLook {
    pub issues: IssueCounts,
    pub pull_requests: PullCounts,
    pub repository: RepositoryLook,
}

#[derive(FromRow)]
struct MirrorCounts {
    issues: i64,
    open_issues: i64,
    assigned: i64,
    stale: i64,
    pulls: i64,
    open_pulls: i64,
}

#[derive(FromRow)]
struct RecordCounts {
    ready: i64,
    needing: i64,
    duplicates: i64,
    adopted: i64,
}

#[derive(FromRow)]
struct SourceFacts {
    required: Option<String>,
    sources: i64,
    imported: i64,
}

#[derive(FromRow)]
struct FactsRow {
    repo: String,
    default_branch: Option<String>,
    branch_protected: Option<String>,
    required_check_names: Option<Json<Vec<String>>>,
    has_agents_file: Option<bool>,
    issue_form_count: Option<i32>,
    facts_at: Option<DateTime<Utc>>,
}

async fn repository_facts(
    conn: &mut PgConnection,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Vec<RepositoryFacts>> {
    let rows: Vec<FactsRow> = sqlx::query_as(
        "SELECT repo, default_branch, branch_protected, required_check_names, has_agents_file, \
           issue_form_count, facts_at \
         FROM ticket_sources WHERE product_id = $1 AND workspace_id = $2 ORDER BY id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| RepositoryFacts {
            repo: row.repo,
            default_branch: row.default_branch,
            branch_protected: row.branch_protected,
            required_checks_on_forge: row
                .required_check_names
                .map(|names| names.0)
                .unwrap_or_default(),
            has_agents_file: row.has_agents_file,
            issue_forms: row.issue_form_count.map(i64::from),
            read_at: row.facts_at.as_ref().map(iso),
        })
        .collect())
}

/// What the Product's mirrored repositories hold, as of `now`.
pub async fn first_look(
    conn: &mut PgConnection,
    workspace: i64,
    product: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<FirstLook> {
    let mirror: MirrorCounts = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE kind = 'issue') AS issues, \
           count(*) FILTER (WHERE kind = 'issue' AND state = 'open') AS open_issues, \
           count(*) FILTER (WHERE kind = 'issue' AND state = 'open' AND jsonb_array_length(assignees) > 0) \
             AS assigned, \
           count(*) FILTER (WHERE kind = 'issue' AND state = 'open' AND forge_updated_at < $3) AS stale, \
           count(*) FILTER (WHERE kind = 'pr') AS pulls, \
           count(*) FILTER (WHERE kind = 'pr' AND state = 'open') AS open_pulls \
         FROM mirror_items WHERE workspace_id = $1 AND product_id = $2 AND gone_at IS NULL",
    )
    .bind(workspace)
    .bind(product)
    .bind(now - TimeDelta::hours(365 * 24))
    .fetch_one(&mut *conn)
    .await?;
    let records: RecordCounts = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE r.stage = 'brief' OR (r.stage = 'intake' AND r.waiting_on = 'agents' \
             AND NOT (r.data -> 'source' ->> 'external')::boolean)) AS ready, \
           count(*) FILTER (WHERE r.waiting_on = 'reporter') AS needing, \
           count(*) FILTER (WHERE EXISTS (SELECT 1 FROM events e WHERE e.record_id = r.id \
             AND e.type = 'intake.closed' AND e.data ->> 'reason' = 'duplicate')) AS duplicates, \
           count(*) FILTER (WHERE r.data -> 'source' -> 'adopted' IS NOT NULL AND EXISTS ( \
             SELECT 1 FROM mirror_items i WHERE i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
               AND i.kind = 'pr' AND i.state = 'open' AND i.gone_at IS NULL \
               AND i.number = (r.data -> 'source' -> 'adopted' ->> 'pr')::integer)) AS adopted \
         FROM records r WHERE r.workspace_id = $1 AND r.product_id = $2",
    )
    .bind(workspace)
    .bind(product)
    .fetch_one(&mut *conn)
    .await?;
    let sources: Option<SourceFacts> = sqlx::query_as(
        "SELECT p.required_checks AS required, count(s.id) AS sources, count(s.imported_at) AS imported \
         FROM products p LEFT JOIN ticket_sources s ON s.product_id = p.id \
         WHERE p.id = $1 AND p.workspace_id = $2 GROUP BY p.id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(&mut *conn)
    .await?;
    let sources = sources.unwrap_or(SourceFacts {
        required: None,
        sources: 0,
        imported: 0,
    });
    let classified = classified_in(
        &mut *conn,
        &ClassifyFilter {
            workspace,
            product: Some(product),
            now,
        },
    )
    .await?;
    let repositories = repository_facts(&mut *conn, workspace, product).await?;
    let adoptable = load_adoptions(conn, Some(workspace), Some(product))
        .await?
        .len();
    let adoptable = i64::try_from(adoptable).unwrap_or(i64::MAX);
    let picked = |action: Action| {
        i64::try_from(classified.iter().filter(|listed| listed.is(action)).count())
            .unwrap_or(i64::MAX)
    };
    let closing = records.adopted + adoptable;
    let required_checks: Vec<String> = sources
        .required
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(FirstLook {
        issues: IssueCounts {
            open: mirror.open_issues,
            ready_for_brief: records.ready + picked(Action::Enter),
            needing_information: records.needing,
            closed_as_duplicate: records.duplicates,
            without_activity_for_a_year: mirror.stale,
            held_for_outside_author: picked(Action::Hold),
            assigned_to_person: mirror.assigned,
        },
        pull_requests: PullCounts {
            open: mirror.open_pulls,
            closing_an_issue: closing,
            not_closing_an_issue: (mirror.open_pulls - closing).max(0),
        },
        repository: RepositoryLook {
            suggest_forge_checks: required_checks.is_empty()
                && repositories
                    .iter()
                    .any(|repo| !repo.required_checks_on_forge.is_empty()),
            required_checks,
            sync_completed: sources.sources > 0 && sources.imported == sources.sources,
            issues_mirrored: mirror.issues,
            pull_requests_mirrored: mirror.pulls,
            repositories,
        },
    })
}
