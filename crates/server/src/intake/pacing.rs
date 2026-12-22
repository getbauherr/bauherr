use bauherr_core::events::Stage;
use bauherr_core::intake::pacing_refusal;
use sqlx::{FromRow, PgConnection};

use super::Result;
use crate::engine::Engine;
use crate::store::records::StoredRecord;

#[derive(FromRow)]
struct Slots {
    open: i64,
    cap: i32,
}

/// Why the Brief of a backlog Ticket may not start now: too many backlog Brief cards wait on the owner.
pub async fn start_refusal(
    conn: &mut PgConnection,
    stored: &StoredRecord,
    stage: Stage,
) -> sqlx::Result<Option<String>> {
    if stage != Stage::Brief || !stored.record.source.backlog {
        return Ok(None);
    }
    let slots: Option<Slots> = sqlx::query_as(
        "SELECT p.backlog_brief_limit AS cap, \
           (SELECT count(*) FROM records r WHERE r.product_id = p.id AND r.id <> $1 \
              AND r.stage = 'brief' AND (r.data -> 'source' ->> 'backlog')::boolean \
              AND (r.card ->> 'card' = 'brief' OR EXISTS ( \
                SELECT 1 FROM stage_runs sr WHERE sr.record_id = r.id AND sr.stage = 'brief' \
                  AND sr.status IN ('queued', 'claimed')))) AS open \
         FROM records self JOIN products p ON p.id = self.product_id WHERE self.id = $1",
    )
    .bind(stored.id)
    .fetch_optional(conn)
    .await?;
    Ok(slots.and_then(|slots| pacing_refusal(slots.open, Some(i64::from(slots.cap)))))
}

async fn parked_ids(conn: &mut PgConnection, near: Option<i64>) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT DISTINCT ON (r.product_id) r.id FROM records r \
         WHERE r.parked IS NOT NULL AND ($1::bigint IS NULL \
           OR r.product_id = (SELECT product_id FROM records WHERE id = $1)) \
         ORDER BY r.product_id, r.rank, r.id",
    )
    .bind(near)
    .fetch_all(conn)
    .await
}

/// The first parked record, by rank, of the Product of `record_id`.
pub async fn parked_near(conn: &mut PgConnection, record_id: i64) -> sqlx::Result<Vec<i64>> {
    parked_ids(conn, Some(record_id)).await
}

/// Advances the first parked record of every Product.
pub async fn resume_parked(pool: &sqlx::PgPool, engine: &Engine) -> Result<()> {
    let mut conn = pool.acquire().await?;
    let ids = parked_ids(&mut conn, None).await?;
    drop(conn);
    for id in ids {
        engine.advance(id).await?;
    }
    Ok(())
}
