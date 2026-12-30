use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::fold::fold;
use bauherr_core::intake::{
    Due, REMINDER, ReporterTiming, StoredEvent, question_posted_at, reporter_due,
};
use bauherr_core::lifecycle::fold_options;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgPool};

use super::Result;
use crate::db::with_record_lock;
use crate::engine::{Engine, lifecycle_config, mirror_item};
use crate::forge_io::writer::{ForgeWriter, Target};
use crate::store::events::{NewEvent, append_event, read_events};
use crate::store::records::read_record;

#[derive(FromRow)]
struct Waiting {
    id: i64,
    remind: i32,
    silent: i32,
}

async fn waiting(pool: &PgPool) -> sqlx::Result<Vec<(i64, ReporterTiming)>> {
    let rows: Vec<Waiting> = sqlx::query_as(
        "SELECT r.id, p.reporter_remind_days AS remind, p.reporter_silent_days AS silent \
         FROM records r JOIN products p ON p.id = r.product_id WHERE r.waiting_on = 'reporter' ORDER BY r.id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let timing = ReporterTiming {
                remind_days: i64::from(row.remind),
                silent_days: i64::from(row.silent),
            };
            (row.id, timing)
        })
        .collect())
}

async fn settle(
    pool: &PgPool,
    id: i64,
    timing: ReporterTiming,
    now: DateTime<Utc>,
) -> Result<Option<Due>> {
    with_record_lock(pool, id, async |conn: &mut PgConnection| {
        let config = lifecycle_config(&mut *conn, id).await?;
        let stored = read_events(&mut *conn, id).await?;
        let state = fold(
            stored.iter().map(|stored| &stored.event),
            fold_options(&config),
        );
        let events: Vec<StoredEvent> = stored
            .into_iter()
            .map(|stored| StoredEvent {
                id: stored.id,
                created_at: stored.created_at,
                event: stored.event,
            })
            .collect();
        let Some(due) = reporter_due(&state, question_posted_at(&events), now, timing) else {
            return Ok(None);
        };
        let event = match due {
            Due::Silent => AppEvent::ReporterSilent {},
            Due::Remind => AppEvent::ReporterReminded {},
        };
        let new = NewEvent {
            event,
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(&mut *conn, id, &new).await?;
        Ok(Some(due))
    })
    .await
}

/// Records a reminder after `remind_days` and silence after `silent_days` for every Ticket that waits on its
/// reporter. A reminder is posted on the issue (a failed post is not retried); silence moves the Ticket on.
pub async fn remind_reporters(
    pool: &PgPool,
    engine: &Engine,
    writer: Option<&ForgeWriter>,
    now: DateTime<Utc>,
) -> Result<()> {
    for (id, timing) in waiting(pool).await? {
        match settle(pool, id, timing, now).await? {
            Some(Due::Remind) => {
                let stored = read_record(pool, id).await?;
                let item = mirror_item(pool, &stored, "issue", stored.record.source.number).await?;
                if let (Some(writer), Some(item_id)) = (writer, item) {
                    let target = Target {
                        record_id: id,
                        item_id,
                    };
                    writer.post_question(target, REMINDER).await.ok();
                }
            }
            Some(Due::Silent) => engine.advance(id).await?,
            None => {}
        }
    }
    Ok(())
}
