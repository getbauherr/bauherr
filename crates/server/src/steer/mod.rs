//! The steering chat of a ticket: the owner talks to the factory, the model answers or proposes a decision or
//! a comment. Steering writes nothing to the ticket; the page takes what is proposed.

mod actions;
mod context;
mod intent;
mod reply;
mod turn;

use sqlx::{PgExecutor, PgPool};

pub use self::actions::{SteerResult, note_undone, steer_ticket};
pub use self::context::{SYSTEM, context_of, system_of};
pub use self::intent::{DecideIntent, Intent, intent_of};
pub use self::reply::{ANSWER, COMMENT_TO_AGENT, SteerReply, parse_reply};
pub use self::turn::{FALLBACK_NOTE, SteerInput, SteerOutcome, UNDONE_NOTE, steer_turn, turns_of};
use crate::conversations::store::create_conversation;

fn steering_title(record_id: i64) -> String {
    format!("Ticket {record_id} steering")
}

/// The conversation the owner steers the ticket in.
pub async fn find_steer_conversation(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM conversations WHERE record_id = $1 AND workspace_id = $2 AND title = $3 \
         ORDER BY id LIMIT 1",
    )
    .bind(record_id)
    .bind(workspace)
    .bind(steering_title(record_id))
    .fetch_optional(db)
    .await
}

/// The steering conversation of the ticket, started when there is none.
pub async fn steer_conversation(
    pool: &PgPool,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<i64> {
    match find_steer_conversation(pool, workspace, record_id).await? {
        Some(found) => Ok(found),
        None => {
            create_conversation(pool, workspace, &steering_title(record_id), Some(record_id)).await
        }
    }
}
