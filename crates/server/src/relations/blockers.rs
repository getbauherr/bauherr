use bauherr_core::fold::fold;
use bauherr_core::lifecycle::Blocker;
use bauherr_core::relations::{RELATION_TYPES, blocker_of, blocking_keys};
use bauherr_core::state::FoldOptions;
use sqlx::{FromRow, PgConnection, PgExecutor};

use crate::store::Result;
use crate::store::events::read_events;
use crate::store::records::StoredRecord;

#[derive(FromRow)]
struct BlockerRow {
    number: i64,
    is_open: bool,
    record_id: Option<i64>,
}

/// The tickets that hold this one back, by number. A blocker with a record counts until it is merged or
/// done; one without counts while its issue is open on the forge.
pub async fn blockers_of(conn: &mut PgConnection, stored: &StoredRecord) -> Result<Vec<Blocker>> {
    let source = &stored.record.source;
    let rows: Vec<BlockerRow> = sqlx::query_as(
        "SELECT b.number::bigint AS number, (b.state = 'open' AND b.gone_at IS NULL) AS is_open,
           rec.id AS record_id
         FROM mirror_items me
         JOIN ticket_relations r ON r.to_item_id = me.id AND r.type = ANY($4)
         JOIN mirror_items b ON b.id = r.from_item_id
         LEFT JOIN records rec ON rec.workspace_id = b.workspace_id AND rec.source_repo = b.repo
           AND rec.source_number = b.number
         WHERE me.workspace_id = $1 AND me.repo = $2 AND me.number = $3 AND me.kind = 'issue'
         ORDER BY b.number",
    )
    .bind(stored.workspace)
    .bind(&source.repo)
    .bind(source.number)
    .bind(blocking_keys(&RELATION_TYPES))
    .fetch_all(&mut *conn)
    .await?;
    let mut blockers = Vec::new();
    for row in rows {
        let state = match row.record_id {
            Some(id) => {
                let events = read_events(&mut *conn, id).await?;
                Some(fold(
                    events.iter().map(|stored| &stored.event),
                    FoldOptions::default(),
                ))
            }
            None => None,
        };
        blockers.extend(blocker_of(row.number, row.is_open, state.as_ref()));
    }
    Ok(blockers)
}

/// The records this ticket blocks that stand at Build with nothing running: they wait for it.
pub async fn blocked_by_record(
    db: impl PgExecutor<'_>,
    stored: &StoredRecord,
) -> sqlx::Result<Vec<i64>> {
    let source = &stored.record.source;
    sqlx::query_scalar(
        "SELECT rec.id FROM mirror_items me
         JOIN ticket_relations r ON r.from_item_id = me.id AND r.type = ANY($4)
         JOIN mirror_items b ON b.id = r.to_item_id
         JOIN records rec ON rec.workspace_id = b.workspace_id AND rec.source_repo = b.repo
           AND rec.source_number = b.number
         WHERE me.workspace_id = $1 AND me.repo = $2 AND me.number = $3 AND me.kind = 'issue'
           AND rec.stage = 'build' AND rec.waiting_on = 'nobody'",
    )
    .bind(stored.workspace)
    .bind(&source.repo)
    .bind(source.number)
    .bind(blocking_keys(&RELATION_TYPES))
    .fetch_all(db)
    .await
}
