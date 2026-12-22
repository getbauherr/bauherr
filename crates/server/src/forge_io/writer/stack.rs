use bauherr_core::fold::fold;
use bauherr_core::state::FoldOptions;
use sqlx::{FromRow, PgConnection, PgExecutor};

use crate::store::Result;
use crate::store::events::read_events;
use crate::store::records::StoredRecord;

/// The pull request another one is stacked on. `number` is its ticket's number when a record has it,
/// else the pull request's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackBase {
    pub number: i64,
    /// Still to be merged: the pull request is open and its ticket is not closed.
    pub open: bool,
}

#[derive(FromRow)]
struct BaseRow {
    number: i64,
    state: String,
    record_number: Option<i64>,
    record_id: Option<i64>,
}

/// The pull request whose branch is the base of pull request `pr` of the record's repository.
pub async fn stack_base_of(
    conn: &mut PgConnection,
    stored: &StoredRecord,
    pr: i64,
) -> Result<Option<StackBase>> {
    let row: Option<BaseRow> = sqlx::query_as(
        "SELECT b.number::bigint AS number, b.state, rec.source_number::bigint AS record_number,
           rec.id AS record_id
         FROM mirror_items c
         JOIN mirror_items b ON b.workspace_id = c.workspace_id AND b.repo = c.repo AND b.kind = 'pr'
           AND b.head_ref = c.base_ref AND b.number <> c.number
         LEFT JOIN records rec ON rec.workspace_id = b.workspace_id AND rec.source_repo = b.repo
           AND rec.pr = b.number
         WHERE c.workspace_id = $1 AND c.repo = $2 AND c.number = $3 AND c.kind = 'pr'
         ORDER BY b.number DESC LIMIT 1",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .bind(pr)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let closed = match row.record_id {
        Some(id) => {
            let events = read_events(conn, id).await?;
            let state = fold(
                events.iter().map(|stored| &stored.event),
                FoldOptions::default(),
            );
            state.closed.is_some()
        }
        None => false,
    };
    Ok(Some(StackBase {
        number: row.record_number.unwrap_or(row.number),
        open: row.state == "open" && !closed,
    }))
}

/// The records at Ship whose pull request is stacked on the pull request of this record.
pub async fn stacked_on_record(
    db: impl PgExecutor<'_>,
    stored: &StoredRecord,
) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT rec.id FROM records me
         JOIN mirror_items b ON b.workspace_id = me.workspace_id AND b.repo = me.source_repo
           AND b.number = me.pr AND b.kind = 'pr'
         JOIN mirror_items c ON c.workspace_id = b.workspace_id AND c.repo = b.repo AND c.kind = 'pr'
           AND c.base_ref = b.head_ref AND c.number <> b.number
         JOIN records rec ON rec.workspace_id = c.workspace_id AND rec.source_repo = c.repo
           AND rec.pr = c.number AND rec.stage = 'ship'
         WHERE me.id = $1",
    )
    .bind(stored.id)
    .fetch_all(db)
    .await
}
