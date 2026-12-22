use bauherr_core::events::{AppEvent, Deferred, parse_event};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::fold_options;
use bauherr_core::record::guard::RecordError;
use bauherr_core::stages::Effect;
use bauherr_core::state::BriefState;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

use super::{Engine, Result, lifecycle_config};
use crate::store::StoreError;
use crate::store::events::read_events;

#[derive(FromRow)]
struct PendingRow {
    id: i64,
    record_id: i64,
    data: Value,
}

struct Pending {
    record_id: i64,
    write: Deferred,
}

#[derive(FromRow)]
struct RecordRow {
    id: i64,
    live: bool,
}

macro_rules! pending_sql {
    ($scope:literal) => {
        concat!(
            "SELECT e.id, e.record_id, e.data FROM events e JOIN records r ON r.id = e.record_id
             JOIN products p ON p.id = r.product_id
             WHERE e.type = 'forge.write.deferred' AND ",
            $scope,
            " AND NOT EXISTS (SELECT 1 FROM events d WHERE d.record_id = e.record_id
                 AND d.type = 'forge.write.done' AND d.data->>'kind' = e.data->>'kind' AND d.id > e.id)
               AND NOT EXISTS (SELECT 1 FROM events s WHERE s.record_id = e.record_id
                 AND s.type = 'forge.write.deferred' AND s.data->>'kind' IN ('close', 'reopen')
                 AND e.data->>'kind' IN ('close', 'reopen') AND s.id > e.id)
             ORDER BY e.id"
        )
    };
}

fn pending(rows: Vec<PendingRow>) -> Result<Vec<Pending>> {
    let mut found = Vec::with_capacity(rows.len());
    for row in rows {
        let parsed = parse_event("forge.write.deferred", Some(&row.data));
        let Ok(AppEvent::ForgeWriteDeferred { write }) = parsed else {
            let corrupt = RecordError::CorruptRecord(format!(
                "Event {} of record {} is no deferred write: repair the stored data.",
                row.id, row.record_id
            ));
            return Err(StoreError::from(corrupt).into());
        };
        found.push(Pending {
            record_id: row.record_id,
            write,
        });
    }
    Ok(found)
}

/// The deferred writes of the Product that were not sent yet, oldest first. Of the deferred closes and
/// reopens of a record only the newest counts.
async fn pending_of_product(db: impl PgExecutor<'_>, product: i64) -> Result<Vec<Pending>> {
    let rows = sqlx::query_as(pending_sql!("r.product_id = $1"))
        .bind(product)
        .fetch_all(db)
        .await?;
    pending(rows)
}

/// The writes that were deferred while a Connection was on hold, of every active Product none of whose
/// Connections is on hold at `now`.
async fn pending_held(db: impl PgExecutor<'_>, now: DateTime<Utc>) -> Result<Vec<Pending>> {
    let rows = sqlx::query_as(pending_sql!(
        "p.state = 'active' AND e.data->>'held' = 'true' AND NOT EXISTS (
           SELECT 1 FROM ticket_sources s JOIN connections c ON c.id = s.connection_id
           WHERE s.product_id = r.product_id AND (c.forge_limits->>'pausedUntil')::timestamptz > $1)"
    ))
    .bind(now)
    .fetch_all(db)
    .await?;
    pending(rows)
}

fn effect_of(write: Deferred) -> Effect {
    match write {
        Deferred::Question { body, .. } => Effect::Question { body },
        Deferred::Close { reason, .. } => Effect::Close { reason },
        Deferred::Review { target, body, .. } => Effect::Review {
            pr: target.number,
            body,
        },
        Deferred::StatusComment { .. } => Effect::Status,
        Deferred::Reopen { .. } => Effect::Reopen,
    }
}

impl Engine {
    async fn send(&self, pending: Pending) -> Result<()> {
        let record_id = pending.record_id;
        if matches!(pending.write, Deferred::Close { .. })
            && !lifecycle_config(&self.pool, record_id).await?.auto_close
        {
            return Ok(());
        }
        self.run_effects(record_id, &[effect_of(pending.write)])
            .await
    }

    async fn work_started(&self, record_id: i64) -> Result<bool> {
        let events = read_events(&self.pool, record_id).await?;
        let config = lifecycle_config(&self.pool, record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        Ok(state.brief == BriefState::Approved)
    }

    /// Sends what a Product deferred while it only observed, once it is active: the kept questions, reviews
    /// and closes, then a step for every live Ticket, then the status comment of every Ticket whose Brief
    /// was approved.
    pub async fn send_deferred(&self, product: i64) -> Result<()> {
        for pending in pending_of_product(&self.pool, product).await? {
            self.send(pending).await?;
        }
        let records: Vec<RecordRow> = sqlx::query_as(
            "SELECT id, (waiting_on <> 'nobody' OR parked IS NOT NULL) AS live FROM records
             WHERE product_id = $1 ORDER BY id",
        )
        .bind(product)
        .fetch_all(&self.pool)
        .await?;
        for record in records.iter().filter(|record| record.live) {
            self.advance(record.id).await?;
        }
        for record in &records {
            if self.work_started(record.id).await? {
                self.run_effects(record.id, &[Effect::Status]).await?;
            }
        }
        Ok(())
    }

    /// Sends the writes that waited for a Connection on hold, where no hold is in force any more.
    pub async fn send_held(&self) -> Result<()> {
        for pending in pending_held(&self.pool, self.now()).await? {
            self.send(pending).await?;
        }
        Ok(())
    }
}
