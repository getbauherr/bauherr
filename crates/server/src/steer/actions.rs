use bauherr_core::decisions::{Person, may_decide};
use bauherr_core::limits::{MESSAGE_TEXT_MAX, js_trim, utf16_len};
use serde::Serialize;
use ts_rs::TS;

use super::steer_conversation;
use super::turn::{SteerInput, SteerOutcome, UNDONE_NOTE, steer_turn};
use crate::conversations::store::{NewMessage, append_message};
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::request_access::request_scope;

/// What the steer action answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct SteerResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub outcome: Option<SteerOutcome>,
}

/// A ticket of the person's Workspace that they may decide on; anything else is a missing ticket.
async fn allowed(state: &AppState, person: &Person, workspace: i64, record_id: i64) -> Result<()> {
    let scope = request_scope(&state.pool, record_id).await?;
    let fits =
        scope.is_some_and(|scope| scope.workspace == workspace) && may_decide(person, workspace);
    if fits {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// The owner talks to the factory about a ticket. `text` is the words of the owner, 1 to 10000 characters
/// once trimmed; anything else is a missing ticket.
pub async fn steer_ticket(
    state: &AppState,
    person: &Person,
    workspace: i64,
    record_id: i64,
    text: &str,
) -> Result<SteerResult> {
    let text = js_trim(text);
    if record_id <= 0 || text.is_empty() || utf16_len(text) > MESSAGE_TEXT_MAX {
        return Err(ApiError::NotFound);
    }
    allowed(state, person, workspace, record_id).await?;
    let input = SteerInput {
        workspace,
        record_id,
        text: text.to_owned(),
    };
    let outcome = steer_turn(&state.pool, state.llm.as_ref(), state.clock.now(), &input).await?;
    Ok(SteerResult {
        error: None,
        outcome: Some(outcome),
    })
}

/// The owner undid what the chat proposed: the chat says nothing was written.
pub async fn note_undone(
    state: &AppState,
    person: &Person,
    workspace: i64,
    record_id: i64,
) -> Result<()> {
    if record_id <= 0 {
        return Err(ApiError::NotFound);
    }
    allowed(state, person, workspace, record_id).await?;
    let conversation_id = steer_conversation(&state.pool, workspace, record_id).await?;
    let message = NewMessage {
        workspace,
        conversation_id,
        role: "assistant",
        text: UNDONE_NOTE,
        file_ids: &[],
    };
    append_message(&mut *state.pool.acquire().await?, &message).await?;
    Ok(())
}
