use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use ts_rs::TS;

use super::context::system_of;
use super::intent::{DecideIntent, Intent, intent_of};
use super::reply::parse_reply;
use super::steer_conversation;
use crate::conversations::store::{ConversationMessage, NewMessage, append_message, list_messages};
use crate::db;
use crate::error::Result;
use crate::state::{ChatRole, ChatTurn, Llm, Tier};
use crate::views::error::store_error;
use crate::views::ticket::ticket;

const HISTORY: usize = 6;

pub const UNDONE_NOTE: &str = "*Undone. Nothing was written.*";

pub const FALLBACK_NOTE: &str = "The factory could not answer; post this as a comment?";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteerInput {
    pub workspace: i64,
    pub record_id: i64,
    pub text: String,
}

/// What the page does with the owner's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum SteerOutcome {
    /// The answer is in the chat; nothing else to do.
    Answer,
    /// Post `body` as a comment on the ticket.
    Comment { body: String },
    /// Take this decision on the card.
    Decide { input: DecideIntent },
}

/// The last messages and the new words as the model gets them: it starts with the owner, and turns of one
/// role are joined.
pub fn turns_of(history: &[ConversationMessage], text: &str) -> Vec<ChatTurn> {
    let role_of = |role: &str| {
        if role == "assistant" {
            ChatRole::Assistant
        } else {
            ChatRole::User
        }
    };
    let skip = history.len().saturating_sub(HISTORY);
    let mut all: Vec<ChatTurn> = history[skip..]
        .iter()
        .map(|message| ChatTurn {
            role: role_of(&message.role),
            content: message.text.clone(),
        })
        .collect();
    all.push(ChatTurn {
        role: ChatRole::User,
        content: text.to_owned(),
    });
    let first = all
        .iter()
        .position(|turn| turn.role == ChatRole::User)
        .unwrap_or(0);
    let mut merged: Vec<ChatTurn> = Vec::new();
    for turn in all.into_iter().skip(first) {
        match merged.last_mut() {
            Some(last) if last.role == turn.role => {
                last.content = format!("{}\n{}", last.content, turn.content);
            }
            _ => merged.push(turn),
        }
    }
    merged
}

async fn store(
    pool: &PgPool,
    input: &SteerInput,
    conversation_id: i64,
    answer: &str,
) -> Result<()> {
    let message = |role, text| NewMessage {
        workspace: input.workspace,
        conversation_id,
        role,
        text,
        file_ids: &[],
    };
    db::transaction(pool, async |conn| -> Result<()> {
        append_message(conn, &message("user", &input.text)).await?;
        append_message(conn, &message("assistant", answer)).await?;
        Ok(())
    })
    .await
}

/// One turn of the steering chat. The ticket and the last messages go to the model; its reply is read as a
/// plain answer, a comment for the agent or a proposed decision. A model that fails leaves the owner's words
/// as a comment to post. The two messages are stored together; the ticket is not touched.
pub async fn steer_turn(
    pool: &PgPool,
    llm: &dyn Llm,
    now: DateTime<Utc>,
    input: &SteerInput,
) -> Result<SteerOutcome> {
    let SteerInput {
        workspace,
        record_id,
        text,
    } = input;
    let view = {
        let mut conn = pool.acquire().await?;
        ticket(&mut conn, *workspace, *record_id, now)
            .await
            .map_err(store_error)?
    };
    let conversation_id = steer_conversation(pool, *workspace, *record_id).await?;
    let history = {
        let mut conn = pool.acquire().await?;
        list_messages(&mut conn, conversation_id).await?
    };
    let turns = turns_of(&history, text);
    let answer = llm
        .complete(*workspace, Tier::Standard, &system_of(&view), &turns)
        .await;
    let Ok(raw) = answer else {
        store(pool, input, conversation_id, FALLBACK_NOTE).await?;
        return Ok(SteerOutcome::Comment { body: text.clone() });
    };
    let intent = intent_of(&view, &parse_reply(&raw));
    store(pool, input, conversation_id, intent.text()).await?;
    Ok(match intent {
        Intent::Decide { input, .. } => SteerOutcome::Decide { input },
        Intent::Comment { body, .. } => SteerOutcome::Comment { body },
        Intent::Answer { .. } | Intent::Refused { .. } => SteerOutcome::Answer,
    })
}
