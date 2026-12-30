use bauherr_core::readiness::CheckId;
use serde::Serialize;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use crate::views::sql::terminal_list;

pub(super) const READINESS_KEY: &str = "readiness-tickets:";

/// The open ticket of a gap: its issue number and, once it entered the factory, its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct OpenTicket {
    pub number: i64,
    pub record_id: Option<i64>,
}

/// A ticket once opened for a check, open or ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub check: String,
    pub number: i64,
    pub open: bool,
    pub record_id: Option<i64>,
}

#[derive(FromRow)]
struct Row {
    check_id: String,
    number: i64,
    record_id: Option<i64>,
    last_end: Option<String>,
    item_state: Option<String>,
}

/// Every ticket opened for a gap of the Product, in the order of its checks' keys.
pub async fn opened_tickets(db: impl PgExecutor<'_>, product: i64) -> sqlx::Result<Vec<Opened>> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT k.key AS check_id, k.value::bigint AS number, rec.id AS record_id, \
           (SELECT e.type FROM events e WHERE e.record_id = rec.id \
             AND e.type IN (",
        terminal_list!(),
        ", 'ticket.restored') ORDER BY e.id DESC LIMIT 1) AS last_end, \
           (SELECT i.state FROM mirror_items i WHERE i.product_id = p.id AND i.kind = 'issue' \
             AND i.number = k.value::integer LIMIT 1) AS item_state \
         FROM products p \
         JOIN instance_state st ON st.key = $2 || p.id::text \
         CROSS JOIN LATERAL jsonb_each_text(st.value) k \
         LEFT JOIN records rec ON rec.product_id = p.id AND rec.source_number = k.value::integer \
           AND rec.data -> 'source' ->> 'readiness' = k.key \
         WHERE p.id = $1 \
         ORDER BY k.key",
    ))
    .bind(product)
    .bind(READINESS_KEY)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let open = if row.record_id.is_none() {
                matches!(row.item_state.as_deref(), None | Some("open"))
            } else {
                matches!(row.last_end.as_deref(), None | Some("ticket.restored"))
            };
            Opened {
                check: row.check_id,
                number: row.number,
                open,
                record_id: row.record_id,
            }
        })
        .collect())
}

/// The open ticket of `check`, if any.
pub fn open_ticket_of(opened: &[Opened], check: CheckId) -> Option<OpenTicket> {
    opened
        .iter()
        .find(|entry| entry.check == check.as_str() && entry.open)
        .map(|entry| OpenTicket {
            number: entry.number,
            record_id: entry.record_id,
        })
}

/// The idempotency key of the forge write that opens the ticket; a later one names the ticket before it.
pub fn readiness_reference(product: i64, check: CheckId, previous: Option<i64>) -> String {
    let after = previous.map_or_else(String::new, |number| format!("-after-{number}"));
    format!("bauherr-readiness-{product}-{check}{after}")
}

/// The Product of a record.
pub async fn product_of_record(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT product_id FROM records WHERE id = $1")
        .bind(record_id)
        .fetch_optional(db)
        .await
}
