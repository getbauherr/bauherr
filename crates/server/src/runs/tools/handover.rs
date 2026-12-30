//! Comments on a request are handed to a run once. A borrowed copy until `crate::requests` has its own.

use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::intake::StoredEvent;
use bauherr_core::requests::{RequestComment, delivered_event, unseen_comments};
use sqlx::{PgConnection, PgPool};

use crate::db::with_record_lock;
use crate::store::Result;
use crate::store::events::{NewEvent, append_event, read_events};
use crate::views::borrowed::comment_file_rows;

/// The comments no run was handed yet.
pub(super) async fn unseen(conn: &mut PgConnection, record_id: i64) -> Result<Vec<RequestComment>> {
    let events: Vec<StoredEvent> = read_events(&mut *conn, record_id)
        .await?
        .into_iter()
        .map(|stored| StoredEvent {
            id: stored.id,
            created_at: stored.created_at,
            event: stored.event,
        })
        .collect();
    let commented = events
        .iter()
        .any(|stored| matches!(stored.event, AppEvent::RequestCommented { .. }));
    let files = if commented {
        comment_file_rows(conn, record_id).await?
    } else {
        Vec::new()
    };
    Ok(unseen_comments(&events, &files))
}

/// The unseen comments, noted as delivered to the run in the same step.
pub(super) async fn hand_over(
    pool: &PgPool,
    record_id: i64,
    run_id: i64,
) -> Result<Vec<RequestComment>> {
    with_record_lock(pool, record_id, async |conn: &mut PgConnection| {
        let comments = unseen(conn, record_id).await?;
        if let Some(event) = delivered_event(&run_id.to_string(), &comments) {
            let delivered = NewEvent {
                event,
                actor: Actor::Factory,
                actor_id: None,
            };
            append_event(conn, record_id, &delivered).await?;
        }
        Ok(comments)
    })
    .await
}
