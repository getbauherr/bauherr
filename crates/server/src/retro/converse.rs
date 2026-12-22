//! The conversation of a Retro: starting it, the model's opening, the owner's answers, accepted proposals.

use bauherr_core::insights::range::RangeInput;
use bauherr_core::limits::js_trim;
use bauherr_core::retro::prompt::{
    ChatTurn as Turn, Documents, Message, MessageRole, RetroContext, TurnRole, parse_reply,
    proposals_of, retry_turns, turns_of, with_agreed,
};
use bauherr_core::retro::schema::{Parts, Reply, RetroError};
use sqlx::PgPool;

use super::history::{instruction_files, ticket_notes};
use super::opening::build_opening;
use super::range::range_of;
use super::store::{
    NewRetro, Retro, add_first_message, add_message, create_retro, load_retro, messages_of,
    save_agreed, unopened_retro,
};
use super::{Result, Who};
use crate::engine::pack::retro_skill;
use crate::state::{AppState, ChatRole, ChatTurn, Tier};
use crate::store::memory::{DocumentTarget, read_document};

/// What starts a Retro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartInput {
    pub product: i64,
    pub range: RangeInput,
    pub label: String,
}

fn not_found() -> RetroError {
    RetroError::NotFound("This Retro does not exist.".to_owned())
}

/// The Retro of the Workspace for a Bauherr of it.
pub(super) async fn open(pool: &PgPool, who: &Who, retro: i64) -> Result<Retro> {
    who.guard()?;
    Ok(load_retro(pool, who.workspace, retro)
        .await?
        .ok_or_else(not_found)?)
}

/// Starts a Retro without asking the model, or returns the one that was started for the same Product and
/// label and has no message yet.
pub async fn start_retro(state: &AppState, who: &Who, input: &StartInput) -> Result<i64> {
    who.guard()?;
    if let Some(waiting) =
        unopened_retro(&state.pool, who.workspace, input.product, &input.label).await?
    {
        return Ok(waiting.id);
    }
    let range = range_of(
        state,
        who.workspace,
        input.product,
        &input.range,
        state.clock.now(),
    )
    .await?;
    let opening = {
        let mut conn = state.pool.acquire().await?;
        build_opening(&mut conn, who.workspace, input.product, range).await?
    };
    Ok(create_retro(
        &state.pool,
        &NewRetro {
            workspace: who.workspace,
            product: input.product,
            from: range.from,
            to: range.to,
            label: input.label.clone(),
            created_by: who.person.id.clone(),
            opening,
        },
    )
    .await?)
}

async fn context_of(state: &AppState, retro: &Retro) -> Result<RetroContext> {
    let pool = &state.pool;
    let Some(opening) = retro.opening.clone() else {
        return Err(RetroError::Invalid("This Retro has no opening.".to_owned()).into());
    };
    let record_ids: Vec<i64> = opening
        .tickets
        .iter()
        .map(|ticket| ticket.record_id)
        .collect();
    let documents = Documents {
        factory: read_document(pool, DocumentTarget::Factory).await?,
        workspace: read_document(
            pool,
            DocumentTarget::Workspace {
                workspace: retro.workspace,
            },
        )
        .await?,
        product: read_document(
            pool,
            DocumentTarget::Product {
                workspace: retro.workspace,
                product: retro.product,
            },
        )
        .await?,
    };
    Ok(RetroContext {
        label: retro.label.clone(),
        opening,
        notes: ticket_notes(pool, &record_ids).await?,
        documents,
        files: instruction_files(pool, &*state.forges, retro.workspace, retro.product).await,
    })
}

async fn complete(
    state: &AppState,
    workspace: i64,
    system: &str,
    turns: &[Turn],
) -> Result<String> {
    let turns: Vec<ChatTurn> = turns
        .iter()
        .map(|turn| ChatTurn {
            role: match turn.role {
                TurnRole::User => ChatRole::User,
                TurnRole::Assistant => ChatRole::Assistant,
            },
            content: turn.content.clone(),
        })
        .collect();
    Ok(state
        .llm
        .complete(workspace, Tier::Standard, system, &turns)
        .await?)
}

/// Asks the model; an answer that cannot be read is asked for once more.
async fn ask(
    state: &AppState,
    workspace: i64,
    context: &RetroContext,
    messages: &[Message],
) -> Result<Reply> {
    let system = retro_skill(&state.config.pack_dir).await?;
    let turns = turns_of(context, messages)?;
    let raw = complete(state, workspace, &system, &turns).await?;
    match parse_reply(&raw) {
        Ok(reply) => Ok(reply),
        Err(RetroError::Invalid(_)) => {
            let again = complete(state, workspace, &system, &retry_turns(&turns, &raw)).await?;
            Ok(parse_reply(&again)?)
        }
        Err(other) => Err(other.into()),
    }
}

fn assistant_parts(reply: &Reply) -> Result<Parts> {
    Ok(Parts {
        proposals: reply.proposals.clone(),
        raw: serde_json::to_string(reply)?,
    })
}

/// Has the model open the conversation, once: a Retro that has a message is left alone.
pub async fn prepare_opening(state: &AppState, who: &Who, retro: i64) -> Result<()> {
    let retro = open(&state.pool, who, retro).await?;
    if !messages_of(&state.pool, retro.id).await?.is_empty() {
        return Ok(());
    }
    let context = context_of(state, &retro).await?;
    let reply = ask(state, who.workspace, &context, &[]).await?;
    let parts = assistant_parts(&reply)?;
    let mut conn = state.pool.acquire().await?;
    add_first_message(&mut conn, &retro, &reply.message, &parts).await?;
    Ok(())
}

async fn agree(pool: &PgPool, retro: &Retro, ids: &[String]) -> Result<()> {
    if let Some(agreed) = with_agreed(&retro.agreed, ids) {
        save_agreed(pool, retro.id, &agreed).await?;
    }
    Ok(())
}

/// The owner's answer, the model's reply to it, and the points the reply says are agreed.
pub async fn send_message(state: &AppState, who: &Who, retro: i64, text: &str) -> Result<()> {
    let retro = open(&state.pool, who, retro).await?;
    let body = js_trim(text);
    if body.is_empty() {
        return Err(RetroError::Invalid("Write an answer first.".to_owned()).into());
    }
    add_message(&state.pool, &retro, MessageRole::Owner, body, None).await?;
    let messages = messages_of(&state.pool, retro.id).await?;
    let context = context_of(state, &retro).await?;
    let reply = ask(state, who.workspace, &context, &messages).await?;
    let parts = assistant_parts(&reply)?;
    add_message(
        &state.pool,
        &retro,
        MessageRole::Assistant,
        &reply.message,
        Some(&parts),
    )
    .await?;
    let known = proposals_of(&messages_of(&state.pool, retro.id).await?);
    let ids: Vec<String> = reply
        .agreed
        .into_iter()
        .filter(|id| known.contains_key(id))
        .collect();
    agree(&state.pool, &retro, &ids).await
}

/// Agrees to one proposal the model made.
pub async fn accept_proposal(state: &AppState, who: &Who, retro: i64, id: &str) -> Result<()> {
    let retro = open(&state.pool, who, retro).await?;
    let known = proposals_of(&messages_of(&state.pool, retro.id).await?);
    if !known.contains_key(id) {
        return Err(RetroError::Invalid("This proposal does not exist.".to_owned()).into());
    }
    agree(&state.pool, &retro, &[id.to_owned()]).await
}
