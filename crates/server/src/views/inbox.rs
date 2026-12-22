//! The inbox: Tickets in four groups by who has to act, newest first, unblocked before blocked.

use std::collections::HashMap;

use bauherr_core::views::iso::iso;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::board::{BoardCard, to_card};
use super::rows::{RowFilter, load_rows};
use super::sql::{
    ago_sql, live_run_sql, live_sql, no_session_sql, scope_sql, stuck_sql, terminal_list,
};
use crate::error::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboxGroup {
    You,
    Working,
    Others,
    Done,
}

impl InboxGroup {
    pub const ALL: [Self; 4] = [Self::You, Self::Working, Self::Others, Self::Done];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::You => "you",
            Self::Working => "working",
            Self::Others => "others",
            Self::Done => "done",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.as_str() == word)
    }
}

/// Where a group continues: the `updatedAt`, `id` and `blocked` of its last card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxCursor {
    pub updated_at: String,
    pub id: i64,
    pub blocked: bool,
}

impl InboxCursor {
    /// The instant of `updatedAt`; anything else is not a cursor.
    pub fn updated(&self) -> Result<DateTime<Utc>, ApiError> {
        DateTime::parse_from_rfc3339(&self.updated_at)
            .map(|at| at.to_utc())
            .map_err(|_| ApiError::NotFound)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct InboxChunk {
    pub cards: Vec<BoardCard>,
    pub total: i64,
    pub cursor: Option<InboxCursor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InboxSizes {
    pub you: i64,
    pub working: i64,
    pub others: i64,
    pub done: i64,
}

#[derive(FromRow)]
struct KeyRow {
    id: i64,
    grp: String,
    blocked: bool,
    n: i64,
    at: DateTime<Utc>,
}

/// Binds `$1` Workspace, `$2` Product, `$3` now.
macro_rules! keys_sql {
    () => {
        concat!(
            "SELECT r.id, CASE \
               WHEN NOT ",
            live_sql!(),
            " THEN 'done' \
               WHEN r.parked IS NOT NULL THEN 'others' \
               WHEN ",
            stuck_sql!(),
            " OR r.waiting_on = 'owner' THEN 'you' \
               WHEN r.waiting_on = 'agents' AND ",
            no_session_sql!("$3"),
            " THEN 'you' \
               WHEN r.waiting_on = 'agents' AND s.id IS NOT NULL THEN 'working' \
               ELSE 'others' END AS grp, \
             (",
            live_sql!(),
            " AND r.parked IS NULL AND NOT ",
            stuck_sql!(),
            " AND r.waiting_on = 'agents' AND ",
            no_session_sql!("$3"),
            ") AS blocked, \
             date_trunc('milliseconds', r.updated_at) AS at \
             FROM records r \
             JOIN products p ON p.id = r.product_id \
             LEFT JOIN stage_runs s ON ",
            live_run_sql!(),
            " LEFT JOIN LATERAL ( \
               SELECT e.created_at AS at, e.data ->> 'reason' AS reason FROM events e \
               WHERE e.record_id = r.id AND e.type IN (",
            terminal_list!(),
            ") ORDER BY e.id DESC LIMIT 1 \
             ) t ON NOT ",
            live_sql!(),
            " WHERE ",
            scope_sql!("$1", "$2"),
            " AND (",
            live_sql!(),
            " OR (r.updated_at >= ",
            ago_sql!("$3", "168 hours"),
            " AND t.reason IS DISTINCT FROM 'archived' AND t.at >= ",
            ago_sql!("$3", "168 hours"),
            "))"
        )
    };
}

async fn cards_of(
    conn: &mut PgConnection,
    filter: &RowFilter,
    ids: Vec<i64>,
) -> sqlx::Result<HashMap<i64, BoardCard>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = load_rows(
        conn,
        &RowFilter {
            ids: Some(ids),
            ..filter.clone()
        },
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| (row.record_id, to_card(row)))
        .collect())
}

fn chunk_of(keys: &[&KeyRow], cards: &mut HashMap<i64, BoardCard>, total: i64) -> InboxChunk {
    InboxChunk {
        cards: keys
            .iter()
            .filter_map(|key| cards.remove(&key.id))
            .collect(),
        total,
        cursor: keys.last().map(|last| InboxCursor {
            updated_at: iso(&last.at),
            id: last.id,
            blocked: last.blocked,
        }),
    }
}

/// The first cards and the total of every group.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Inbox {
    pub you: InboxChunk,
    pub working: InboxChunk,
    pub others: InboxChunk,
    pub done: InboxChunk,
}

pub async fn load_inbox(
    conn: &mut PgConnection,
    filter: &RowFilter,
    first: InboxSizes,
) -> sqlx::Result<Inbox> {
    let found: Vec<KeyRow> = sqlx::query_as(concat!(
        "SELECT w.* FROM ( \
           SELECT k.*, row_number() OVER (PARTITION BY grp ORDER BY blocked, at DESC, id DESC) AS rn, \
             count(*) OVER (PARTITION BY grp) AS n \
           FROM (",
        keys_sql!(),
        ") k) w \
         WHERE w.rn <= CASE w.grp WHEN 'you' THEN $4::bigint WHEN 'working' THEN $5::bigint \
           WHEN 'others' THEN $6::bigint ELSE $7::bigint END \
         ORDER BY w.grp, w.rn"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(filter.now)
    .bind(first.you)
    .bind(first.working)
    .bind(first.others)
    .bind(first.done)
    .fetch_all(&mut *conn)
    .await?;
    let mut cards = cards_of(conn, filter, found.iter().map(|key| key.id).collect()).await?;
    let mut chunk = |group: InboxGroup| {
        let mine: Vec<&KeyRow> = found
            .iter()
            .filter(|key| InboxGroup::from_word(&key.grp) == Some(group))
            .collect();
        chunk_of(&mine, &mut cards, mine.first().map_or(0, |key| key.n))
    };
    Ok(Inbox {
        you: chunk(InboxGroup::You),
        working: chunk(InboxGroup::Working),
        others: chunk(InboxGroup::Others),
        done: chunk(InboxGroup::Done),
    })
}

/// Up to `limit` cards of `group` after `after`; the total is not counted (0).
pub async fn inbox_more(
    conn: &mut PgConnection,
    filter: &RowFilter,
    group: InboxGroup,
    after: &InboxCursor,
    limit: i64,
) -> Result<InboxChunk, ApiError> {
    let updated = after.updated()?;
    let found: Vec<KeyRow> = sqlx::query_as(concat!(
        "SELECT k.*, 0::bigint AS n FROM (",
        keys_sql!(),
        ") k WHERE k.grp = $4 AND (k.blocked > $5 OR (k.blocked = $5 \
           AND (k.at, k.id) < ($6::timestamptz, $7::bigint))) \
         ORDER BY k.blocked, k.at DESC, k.id DESC LIMIT $8"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(filter.now)
    .bind(group.as_str())
    .bind(after.blocked)
    .bind(updated)
    .bind(after.id)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    let mut cards = cards_of(conn, filter, found.iter().map(|key| key.id).collect()).await?;
    Ok(chunk_of(&found.iter().collect::<Vec<_>>(), &mut cards, 0))
}
