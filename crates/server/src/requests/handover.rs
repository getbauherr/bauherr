use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::requests::{RequestComment, delivered_event, unseen_comments as unseen};
use sqlx::{PgConnection, PgPool};

use super::Result;
use super::comments::{core_events, load_comment_files};
use crate::db;
use crate::store::events::{NewEvent, append_event, read_events};

/// The comments no run was handed yet, in order.
pub async fn unseen_comments(db: &mut PgConnection, record_id: i64) -> Result<Vec<RequestComment>> {
    let events = read_events(&mut *db, record_id).await?;
    if !events
        .iter()
        .any(|stored| matches!(stored.event, AppEvent::RequestCommented { .. }))
    {
        return Ok(Vec::new());
    }
    let files = load_comment_files(&mut *db, record_id).await?;
    Ok(unseen(&core_events(&events), &files))
}

async fn record_delivery(
    db: &mut PgConnection,
    record_id: i64,
    run_id: i64,
    comments: &[RequestComment],
) -> Result<()> {
    if let Some(event) = delivered_event(&run_id.to_string(), comments) {
        let delivered = NewEvent {
            event,
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(&mut *db, record_id, &delivered).await?;
    }
    Ok(())
}

/// Waits for every comment being written: an event insert holds a share lock on the record row.
async fn wait_for_writers(db: &mut PgConnection, record_id: i64) -> sqlx::Result<()> {
    sqlx::query("SELECT id FROM records WHERE id = $1 FOR UPDATE")
        .bind(record_id)
        .fetch_optional(db)
        .await?;
    Ok(())
}

/// Reads the unseen comments and records them as given to the run, in one locked transaction: two runs never
/// get the same comment.
pub async fn hand_over(pool: &PgPool, record_id: i64, run_id: i64) -> Result<Vec<RequestComment>> {
    db::with_record_lock(pool, record_id, async |conn: &mut PgConnection| {
        wait_for_writers(conn, record_id).await?;
        let comments = unseen_comments(conn, record_id).await?;
        record_delivery(conn, record_id, run_id, &comments).await?;
        Ok(comments)
    })
    .await
}

/// Records that the run was given `comments`, for a caller that read them itself.
pub async fn mark_delivered(
    pool: &PgPool,
    record_id: i64,
    run_id: i64,
    comments: &[RequestComment],
) -> Result<()> {
    db::with_record_lock(pool, record_id, async |conn: &mut PgConnection| {
        wait_for_writers(conn, record_id).await?;
        record_delivery(conn, record_id, run_id, comments).await
    })
    .await
}
