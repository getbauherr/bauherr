//! Lane windows of the board: the first cards of every lane, the cards after a cursor, the lane totals.

use bauherr_core::events::Stage;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use super::rows::{RowFilter, TicketRow, bind_filter, row_order, rows_sql};
use super::sql::ago_sql;
use crate::error::ApiError;

/// Where a lane continues: the `rank`, `enteredAt` and `id` of its last card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LaneCursor {
    pub rank: f64,
    pub entered_at: String,
    pub id: i64,
}

impl LaneCursor {
    /// The instant of `enteredAt`; anything else is not a cursor.
    pub fn entered(&self) -> Result<DateTime<Utc>, ApiError> {
        DateTime::parse_from_rfc3339(&self.entered_at)
            .map(|at| at.to_utc())
            .map_err(|_| ApiError::NotFound)
    }
}

/// The rows of `rows_sql!` with the lane each belongs to: its stage while live, else `done`.
macro_rules! lanes_sql {
    () => {
        concat!(
            "(SELECT b.*, CASE WHEN b.waiting_on <> 'nobody' OR b.parked IS NOT NULL THEN b.stage ELSE 'done' END \
             AS lane FROM (",
            rows_sql!(),
            ") b) q"
        )
    };
}

/// Every parked row and the first `limit` rows of each lane, in board order. The done lane holds only
/// Tickets that ended in the last seven days.
pub async fn load_lanes(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
    limit: i64,
) -> sqlx::Result<Vec<TicketRow>> {
    bind_filter(
        concat!(
            "SELECT w.* FROM ( \
               SELECT q.*, row_number() OVER (PARTITION BY q.lane, q.parked IS NOT NULL ORDER BY ",
            row_order!(),
            ") AS rn FROM ",
            lanes_sql!(),
            " WHERE q.parked IS NOT NULL OR q.lane <> 'done' OR q.terminal_at >= ",
            ago_sql!("$3", "168 hours"),
            ") w WHERE w.parked IS NOT NULL OR w.rn <= $7 ORDER BY ",
            row_order!()
        ),
        filter,
    )
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Up to `limit` cards of the lane `stage` after `after`, parked ones left out.
pub async fn load_lane_after(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
    stage: Stage,
    after: &LaneCursor,
    limit: i64,
) -> Result<Vec<TicketRow>, ApiError> {
    let entered = after.entered()?;
    Ok(bind_filter(
        concat!(
            "SELECT q.* FROM ",
            lanes_sql!(),
            " WHERE q.parked IS NULL AND q.lane = $7 \
               AND (q.rank, q.entered_at, q.id) > ($8::float8, $9::timestamptz, $10::bigint) \
             ORDER BY ",
            row_order!(),
            " LIMIT $11"
        ),
        filter,
    )
    .bind(stage.as_str())
    .bind(after.rank)
    .bind(entered)
    .bind(after.id)
    .bind(limit)
    .fetch_all(db)
    .await?)
}

/// A value for each stage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ByStage<T> {
    pub intake: T,
    pub brief: T,
    pub build: T,
    pub verify: T,
    pub ship: T,
    pub done: T,
}

impl<T> ByStage<T> {
    pub fn of_mut(&mut self, stage: Stage) -> &mut T {
        match stage {
            Stage::Intake => &mut self.intake,
            Stage::Brief => &mut self.brief,
            Stage::Build => &mut self.build,
            Stage::Verify => &mut self.verify,
            Stage::Ship => &mut self.ship,
            Stage::Done => &mut self.done,
        }
    }
}

#[derive(FromRow)]
struct LaneCount {
    lane: String,
    n: i64,
}

/// The non-parked cards of each lane; the done lane counts the last seven days.
pub async fn load_lane_totals(
    db: impl PgExecutor<'_>,
    filter: &RowFilter,
) -> sqlx::Result<ByStage<i64>> {
    let counts: Vec<LaneCount> = bind_filter(
        concat!(
            "SELECT q.lane, count(*) AS n FROM ",
            lanes_sql!(),
            " WHERE q.parked IS NULL AND (q.lane <> 'done' OR q.terminal_at >= ",
            ago_sql!("$3", "168 hours"),
            ") GROUP BY q.lane"
        ),
        filter,
    )
    .fetch_all(db)
    .await?;
    let mut totals = ByStage::default();
    for count in counts {
        if let Some(stage) = Stage::from_word(&count.lane) {
            *totals.of_mut(stage) = count.n;
        }
    }
    Ok(totals)
}
