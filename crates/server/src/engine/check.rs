use bauherr_core::stages::{BriefResult, NO_MOCKUP, Problem, UNKNOWN_TICKET, brief_problems};
use sqlx::PgConnection;

use crate::relations::proposal::refused_relations;
use crate::store::runs::Run;

async fn unknown_relations(
    conn: &mut PgConnection,
    record_id: i64,
    result: &BriefResult,
) -> sqlx::Result<Vec<Problem>> {
    if result.relations.is_empty() {
        return Ok(Vec::new());
    }
    let numbers: Vec<i64> = result.relations.iter().map(|r| r.ticket).collect();
    let known: Vec<i64> = sqlx::query_scalar(
        "SELECT m.number::bigint FROM records r JOIN mirror_items m
           ON m.workspace_id = r.workspace_id AND m.repo = r.data->'source'->>'repo' AND m.kind = 'issue'
         WHERE r.id = $1 AND m.number = ANY($2) AND m.number <> (r.data->'source'->>'number')::bigint",
    )
    .bind(record_id)
    .bind(&numbers)
    .fetch_all(conn)
    .await?;
    let unknown = numbers
        .iter()
        .enumerate()
        .filter(|(_, n)| !known.contains(n));
    Ok(unknown
        .map(|(at, number)| Problem {
            path: format!("relations.{at}.ticket"),
            message: format!("#{number} {UNKNOWN_TICKET}"),
        })
        .collect())
}

async fn has_mockup(conn: &mut PgConnection, run: &Run) -> sqlx::Result<bool> {
    let executor: Option<String> = sqlx::query_scalar(
        "SELECT coalesce(p.executor, 'session') FROM records r
         JOIN products p ON p.id = r.product_id WHERE r.id = $1",
    )
    .bind(run.record_id)
    .fetch_optional(&mut *conn)
    .await?;
    if executor.as_deref() == Some("runner") {
        return Ok(true);
    }
    let found: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM attachments WHERE run_id = $1 AND kind = 'mockup' AND content IS NOT NULL LIMIT 1",
    )
    .bind(run.id)
    .fetch_optional(conn)
    .await?;
    Ok(found.is_some())
}

/// What a Brief still lacks that only the database shows: a relation to a ticket that is not one, a relation
/// the rules refuse, the mockup of a visible change. A Product worked by the runner needs no mockup.
pub(super) async fn brief_check(
    conn: &mut PgConnection,
    run: &Run,
    result: &BriefResult,
) -> sqlx::Result<Vec<Problem>> {
    let mut problems = brief_problems(result);
    let unknown = unknown_relations(&mut *conn, run.record_id, result).await?;
    if unknown.is_empty() {
        problems.extend(refused_relations(&mut *conn, run.record_id, &result.relations).await?);
    } else {
        problems.extend(unknown);
    }
    if result.visible && !has_mockup(conn, run).await? {
        problems.push(Problem {
            path: "visible".to_owned(),
            message: NO_MOCKUP.to_owned(),
        });
    }
    Ok(problems)
}
