use std::path::Path;

use bauherr_core::requests::{
    Asked, CLOSED_TURN, DraftData, DraftState, ModelReply, RETRY_LINE, RequestError, apply,
    checked, offer, offer_text, offers_similar, parse_reply, system_of, turn_content,
};
use sqlx::{PgConnection, PgPool};

use super::Result;
use super::similar::similar_open;
use super::store::{Draft, DraftChange, load_draft, save_draft};
use crate::conversations::store::{NewMessage, append_message, list_messages};
use crate::db;
use crate::engine::pack::request_skill;
use crate::state::{ChatRole, ChatTurn, Llm, Tier};

/// What the person said: a text and the files already uploaded to the conversation.
#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    pub conversation_id: i64,
    pub text: &'a str,
    pub file_ids: &'a [i64],
}

async fn turns_of(pool: &PgPool, conversation_id: i64) -> Result<Vec<ChatTurn>> {
    let mut conn = pool.acquire().await?;
    let messages = list_messages(&mut conn, conversation_id).await?;
    Ok(messages
        .into_iter()
        .map(|message| {
            let names: Vec<String> = message.files.into_iter().map(|file| file.name).collect();
            ChatTurn {
                role: if message.role == "user" {
                    ChatRole::User
                } else {
                    ChatRole::Assistant
                },
                content: turn_content(&message.text, &names),
            }
        })
        .collect())
}

async fn say(pool: &PgPool, draft: &Draft, text: &str) -> Result<()> {
    let message = NewMessage {
        workspace: draft.workspace_id,
        conversation_id: draft.conversation_id,
        role: "assistant",
        text,
        file_ids: &[],
    };
    db::transaction(pool, async |conn: &mut PgConnection| {
        append_message(conn, &message).await.map(|_| ())
    })
    .await?;
    Ok(())
}

/// Offers the open request the person may mean instead; true when one was offered and the turn ends.
async fn offer_similar(pool: &PgPool, draft: &Draft) -> Result<bool> {
    let said: Vec<String> = turns_of(pool, draft.conversation_id)
        .await?
        .into_iter()
        .filter(|turn| turn.role == ChatRole::User)
        .map(|turn| turn.content)
        .collect();
    let similar =
        similar_open(pool, draft.workspace_id, draft.product_id, &said.join("\n")).await?;
    let data = offer(&draft.data, similar.clone());
    let change = DraftChange {
        data: Some(&data),
        ..DraftChange::default()
    };
    save_draft(pool, draft.conversation_id, change).await?;
    match similar {
        Some(found) => {
            say(pool, draft, &offer_text(&found)).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

async fn model_reply(
    llm: &dyn Llm,
    workspace: i64,
    system: &str,
    turns: &[ChatTurn],
    rounds: i64,
) -> Result<Asked> {
    let raw = llm
        .complete(workspace, Tier::Standard, system, turns)
        .await?;
    if let Ok(asked) = parse_reply(&raw).and_then(|reply: ModelReply| checked(rounds, reply)) {
        return Ok(asked);
    }
    let mut retry = turns.to_vec();
    retry.push(ChatTurn {
        role: ChatRole::Assistant,
        content: raw,
    });
    retry.push(ChatTurn {
        role: ChatRole::User,
        content: RETRY_LINE.to_owned(),
    });
    let again = llm
        .complete(workspace, Tier::Standard, system, &retry)
        .await?;
    Ok(checked(rounds, parse_reply(&again)?)?)
}

/// One turn of the chat: stores the message, offers a similar open request on the first turn, else asks the
/// model (once more when its answer does not fit) and stores its reply and the new draft.
pub async fn take_turn(
    pool: &PgPool,
    llm: &dyn Llm,
    pack_dir: &Path,
    input: &Turn<'_>,
) -> Result<()> {
    let draft = {
        let mut conn = pool.acquire().await?;
        load_draft(&mut conn, input.conversation_id).await?
    }
    .ok_or_else(|| RequestError::Invalid("This request does not exist.".to_owned()))?;
    if draft.state.0 != DraftState::Open {
        return Err(RequestError::Invalid(CLOSED_TURN.to_owned()).into());
    }
    let message = NewMessage {
        workspace: draft.workspace_id,
        conversation_id: draft.conversation_id,
        role: "user",
        text: input.text,
        file_ids: input.file_ids,
    };
    db::transaction(pool, async |conn: &mut PgConnection| {
        append_message(conn, &message).await.map(|_| ())
    })
    .await?;
    if offers_similar(&draft.data) && offer_similar(pool, &draft).await? {
        return Ok(());
    }
    let data = DraftData {
        questions: Vec::new(),
        offered: true,
        ..draft.data.clone()
    };
    let skill = request_skill(pack_dir).await?;
    let turns = turns_of(pool, draft.conversation_id).await?;
    let system = system_of(&skill, &data);
    let Asked { reply, refused } =
        model_reply(llm, draft.workspace_id, &system, &turns, data.rounds).await?;
    let (next, text) = apply(&data, &reply, refused);
    say(pool, &draft, &text).await?;
    let change = DraftChange {
        data: Some(&next),
        ..DraftChange::default()
    };
    save_draft(pool, draft.conversation_id, change).await?;
    Ok(())
}
