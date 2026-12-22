use std::collections::HashMap;
use std::collections::hash_map::Entry;

use bauherr_core::readiness::{NOT_STARTED_AFTER_MS, Pull, RECENT_PULLS};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

/// Why a pull request that was built got no checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum NotStartedCause {
    Conflict,
    CiDown,
    NoWorkflow,
}

/// A ticket whose pull request has waited for its checks for over an hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NotStarted {
    pub record_id: i64,
    pub number: i64,
    pub product: i64,
    pub since: String,
    pub waited_minutes: i64,
    pub cause: NotStartedCause,
    pub text: String,
}

/// `product` and `record` narrow the search; `now` is the clock of the call.
#[derive(Debug, Clone, Copy)]
pub struct NotStartedFilter {
    pub workspace: i64,
    pub now: DateTime<Utc>,
    pub product: Option<i64>,
    pub record: Option<i64>,
}

#[derive(FromRow)]
struct WaitingRow {
    id: i64,
    number: i64,
    product_id: i64,
    since: DateTime<Utc>,
    conflicts: bool,
    base_ref: Option<String>,
}

#[derive(FromRow)]
struct ChecksRow {
    checks: Json<Vec<String>>,
}

fn cause_of(conflicts: bool, recent: &[Pull]) -> NotStartedCause {
    if conflicts {
        NotStartedCause::Conflict
    } else if !recent.is_empty() && recent.iter().all(|pull| pull.checks.is_empty()) {
        NotStartedCause::CiDown
    } else {
        NotStartedCause::NoWorkflow
    }
}

fn cause_text(cause: NotStartedCause, base: Option<&str>) -> String {
    match cause {
        NotStartedCause::Conflict => format!(
            "The pull request conflicts with {}: a conflicting pull request gets no CI.",
            base.unwrap_or("its base")
        ),
        NotStartedCause::CiDown => format!(
            "No workflow ran on the last {RECENT_PULLS} pull requests either: CI is down or missing."
        ),
        NotStartedCause::NoWorkflow => "No workflow matched this change.".to_owned(),
    }
}

/// The last ten pull requests of the Product, newest first, with the names of the checks that ran on each.
pub async fn recent_pulls(conn: &mut PgConnection, product: i64) -> sqlx::Result<Vec<Pull>> {
    let rows: Vec<ChecksRow> = sqlx::query_as(
        "SELECT coalesce((SELECT jsonb_agg(DISTINCT c.name) FROM mirror_checks c WHERE c.item_id = p.id), \
           '[]'::jsonb) AS checks \
         FROM ( \
           SELECT i.id FROM mirror_items i \
           WHERE i.product_id = $1 AND i.kind = 'pr' AND i.gone_at IS NULL \
           ORDER BY i.forge_created_at DESC NULLS LAST, i.id DESC LIMIT $2 \
         ) p",
    )
    .bind(product)
    .bind(i64::try_from(RECENT_PULLS).unwrap_or(i64::MAX))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Pull {
            checks: row.checks.0,
        })
        .collect())
}

async fn waiting_rows(
    conn: &mut PgConnection,
    filter: &NotStartedFilter,
) -> sqlx::Result<Vec<WaitingRow>> {
    sqlx::query_as(
        "SELECT r.id, r.source_number::bigint AS number, r.product_id, pe.created_at AS since, \
           (i.conflict_sha IS NOT NULL AND i.conflict_sha = i.head_sha) AS conflicts, i.base_ref \
         FROM records r \
         JOIN products p ON p.id = r.product_id AND btrim(coalesce(p.required_checks, '')) <> '' \
         JOIN LATERAL ( \
           SELECT e.created_at, e.data ->> 'patchId' AS patch_id, e.data ->> 'headSha' AS head_sha, \
             (e.data ->> 'pr')::integer AS pr \
           FROM events e WHERE e.record_id = r.id AND e.type IN ('build.submitted', 'pull.adopted') \
           ORDER BY e.id DESC LIMIT 1) pe ON true \
         JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
           AND i.number = pe.pr AND i.kind = 'pr' AND i.state = 'open' AND i.head_sha = pe.head_sha \
         WHERE r.workspace_id = $1 AND r.stage = 'verify' AND r.waiting_on <> 'nobody' \
           AND r.parked IS NULL AND pe.created_at <= $2 \
           AND ($3::bigint IS NULL OR r.product_id = $3) AND ($4::bigint IS NULL OR r.id = $4) \
           AND NOT EXISTS (SELECT 1 FROM mirror_checks c WHERE c.item_id = i.id AND c.sha = pe.head_sha) \
           AND NOT EXISTS (SELECT 1 FROM events d WHERE d.record_id = r.id AND d.type = 'checks.finished' \
             AND d.data ->> 'patchId' = pe.patch_id) \
         ORDER BY pe.created_at, r.id",
    )
    .bind(filter.workspace)
    .bind(filter.now - TimeDelta::milliseconds(NOT_STARTED_AFTER_MS))
    .bind(filter.product)
    .bind(filter.record)
    .fetch_all(conn)
    .await
}

/// The Tickets whose checks did not start within an hour of the push, oldest push first, with the likely cause.
pub async fn load_not_started(
    conn: &mut PgConnection,
    filter: &NotStartedFilter,
) -> sqlx::Result<Vec<NotStarted>> {
    let mut pulls: HashMap<i64, Vec<Pull>> = HashMap::new();
    let mut found = Vec::new();
    for row in waiting_rows(conn, filter).await? {
        let recent = match pulls.entry(row.product_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(vacant) => vacant.insert(recent_pulls(conn, row.product_id).await?),
        };
        let cause = cause_of(row.conflicts, recent);
        found.push(NotStarted {
            record_id: row.id,
            number: row.number,
            product: row.product_id,
            since: iso(&row.since),
            waited_minutes: (filter.now - row.since)
                .num_milliseconds()
                .div_euclid(60_000),
            cause,
            text: cause_text(cause, row.base_ref.as_deref()),
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(names: &[&str]) -> Pull {
        Pull {
            checks: names.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn the_cause_follows_conflict_then_silent_ci_then_a_missing_workflow() {
        let silent = vec![pull(&[]); 3];
        let ran = vec![pull(&["ci"]), pull(&[])];
        let cases = [
            (true, &silent, NotStartedCause::Conflict),
            (false, &silent, NotStartedCause::CiDown),
            (false, &ran, NotStartedCause::NoWorkflow),
            (false, &Vec::new(), NotStartedCause::NoWorkflow),
        ];
        for (conflicts, pulls, expected) in cases {
            assert_eq!(cause_of(conflicts, pulls), expected);
        }
    }

    #[test]
    fn each_cause_has_its_sentence() {
        assert_eq!(
            cause_text(NotStartedCause::Conflict, Some("main")),
            "The pull request conflicts with main: a conflicting pull request gets no CI."
        );
        assert_eq!(
            cause_text(NotStartedCause::Conflict, None),
            "The pull request conflicts with its base: a conflicting pull request gets no CI."
        );
        assert_eq!(
            cause_text(NotStartedCause::CiDown, None),
            "No workflow ran on the last 10 pull requests either: CI is down or missing."
        );
        assert_eq!(
            cause_text(NotStartedCause::NoWorkflow, None),
            "No workflow matched this change."
        );
    }
}
