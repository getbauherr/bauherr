//! The requests of a Product as the portal pages them: by bucket or by sender, newest change first.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use super::request_status::{RequestFilter, Viewer};
use super::rows::{RowFilter, TicketRow, bind_filter, rows_sql};
use crate::api::iso;

macro_rules! bucket_sql {
    () => {
        "CASE WHEN q.waiting_on <> 'nobody' OR q.parked IS NOT NULL THEN 'open' \
    WHEN q.terminal_type IN ('result.accepted', 'production.approved', 'ticket.done-elsewhere') THEN 'live' \
    ELSE 'closed' END"
    };
}

macro_rules! mine_sql {
    () => {
        "(lower(q.reporter) = ANY($7) OR q.id = ANY($8))"
    };
}

/// Where the next page of a list starts: the change time of the last row and its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RequestCursor {
    pub changed_at: String,
    pub id: i64,
}

impl RequestCursor {
    /// The instant of the cursor; `None` unless it is an ISO instant in UTC (`...Z`) and the id is positive.
    pub fn instant(&self) -> Option<DateTime<Utc>> {
        if self.id < 1 || !self.changed_at.ends_with('Z') {
            return None;
        }
        DateTime::parse_from_rfc3339(&self.changed_at)
            .ok()
            .map(|at| at.with_timezone(&Utc))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestPage {
    pub rows: Vec<TicketRow>,
    pub cursor: Option<RequestCursor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[ts(export)]
pub struct RequestCounts {
    pub open: i64,
    pub live: i64,
    pub closed: i64,
    pub mine: i64,
}

#[derive(FromRow)]
struct CountRow {
    bucket: String,
    n: i64,
    mine: i64,
}

/// How many requests each bucket holds and how many of them the viewer sent.
pub async fn request_counts(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
    viewer: &Viewer,
) -> sqlx::Result<RequestCounts> {
    let rows: Vec<CountRow> = bind_filter(
        concat!(
            "SELECT ",
            bucket_sql!(),
            " AS bucket, count(*) AS n, count(*) FILTER (WHERE ",
            mine_sql!(),
            ") AS mine FROM (",
            rows_sql!(),
            ") q GROUP BY 1"
        ),
        filter,
    )
    .bind(&viewer.forge_logins)
    .bind(&viewer.sent_record_ids)
    .fetch_all(db)
    .await?;
    let mut counts = RequestCounts::default();
    for row in rows {
        match row.bucket.as_str() {
            "open" => counts.open = row.n,
            "live" => counts.live = row.n,
            _ => counts.closed = row.n,
        }
        counts.mine += row.mine;
    }
    Ok(counts)
}

/// `limit` requests of `show` after `after`. The cursor is set only when the page is full.
pub async fn request_page(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
    viewer: &Viewer,
    show: RequestFilter,
    after: Option<(DateTime<Utc>, i64)>,
    limit: i64,
) -> sqlx::Result<RequestPage> {
    let word = match show {
        RequestFilter::Open => "open",
        RequestFilter::Live => "live",
        RequestFilter::Closed => "closed",
        RequestFilter::Mine => "mine",
    };
    let rows: Vec<TicketRow> = bind_filter(
        concat!(
            "SELECT q.* FROM (",
            rows_sql!(),
            ") q WHERE (CASE WHEN $9 = 'mine' THEN ",
            mine_sql!(),
            " ELSE ",
            bucket_sql!(),
            " = $9 END) \
             AND ($10::timestamptz IS NULL OR (q.changed_at, q.id) < ($10, $11)) \
             ORDER BY q.changed_at DESC, q.id DESC LIMIT $12"
        ),
        filter,
    )
    .bind(&viewer.forge_logins)
    .bind(&viewer.sent_record_ids)
    .bind(word)
    .bind(after.map(|(at, _)| at))
    .bind(after.map(|(_, id)| id))
    .bind(limit)
    .fetch_all(db)
    .await?;
    let cursor = rows
        .last()
        .filter(|_| i64::try_from(rows.len()).is_ok_and(|n| n == limit))
        .map(|last| RequestCursor {
            changed_at: iso(last.changed_at),
            id: last.record_id,
        });
    Ok(RequestPage { rows, cursor })
}
