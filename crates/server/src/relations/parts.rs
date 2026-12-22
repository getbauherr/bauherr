use bauherr_core::fold::fold;
use bauherr_core::relations::{Part, part_finished, parts_unfinished};
use bauherr_core::state::FoldOptions;
use sqlx::{FromRow, PgConnection, PgExecutor};

use crate::store::Result;
use crate::store::events::read_events;

#[derive(FromRow)]
struct PartRow {
    id: i64,
    number: i64,
    title: String,
    is_open: bool,
    record: Option<i64>,
    stage: Option<String>,
}

/// The tickets that are part of this record's ticket, by number, each with whether it is finished.
pub async fn parts_of(conn: &mut PgConnection, record_id: i64) -> Result<Vec<Part>> {
    let rows: Vec<PartRow> = sqlx::query_as(
        "SELECT c.id, c.number::bigint AS number, c.title, (c.state = 'open') AS is_open, rec.id AS record,
           rec.stage
         FROM records mine
         JOIN mirror_items me ON me.workspace_id = mine.workspace_id AND me.repo = mine.source_repo
           AND me.number = mine.source_number AND me.kind = 'issue'
         JOIN ticket_relations r ON r.to_item_id = me.id AND r.type = 'part-of'
         JOIN mirror_items c ON c.id = r.from_item_id AND c.gone_at IS NULL
         LEFT JOIN records rec ON rec.workspace_id = c.workspace_id AND rec.source_repo = c.repo
           AND rec.source_number = c.number
         WHERE mine.id = $1
         ORDER BY c.number",
    )
    .bind(record_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut parts = Vec::with_capacity(rows.len());
    for row in rows {
        let state = match row.record {
            Some(id) => {
                let events = read_events(&mut *conn, id).await?;
                Some(fold(
                    events.iter().map(|stored| &stored.event),
                    FoldOptions::default(),
                ))
            }
            None => None,
        };
        parts.push(Part {
            item_id: row.id,
            number: row.number,
            title: row.title,
            open: row.is_open,
            stage: row.stage,
            record_id: row.record,
            finished: part_finished(row.is_open, state.as_ref()),
        });
    }
    Ok(parts)
}

/// The numbers of the parts that are not finished.
pub async fn unfinished_parts(conn: &mut PgConnection, record_id: i64) -> Result<Vec<i64>> {
    Ok(parts_unfinished(&parts_of(conn, record_id).await?))
}

/// The records this ticket is part of that stand at Ship with nothing running: they wait for their parts.
pub async fn waiting_epics_of(db: impl PgExecutor<'_>, record_id: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT parent.id FROM records mine
         JOIN mirror_items me ON me.workspace_id = mine.workspace_id AND me.repo = mine.source_repo
           AND me.number = mine.source_number AND me.kind = 'issue'
         JOIN ticket_relations r ON r.from_item_id = me.id AND r.type = 'part-of'
         JOIN mirror_items p ON p.id = r.to_item_id
         JOIN records parent ON parent.workspace_id = p.workspace_id AND parent.source_repo = p.repo
           AND parent.source_number = p.number
         WHERE mine.id = $1 AND parent.stage = 'ship' AND parent.waiting_on = 'nobody'",
    )
    .bind(record_id)
    .fetch_all(db)
    .await
}
