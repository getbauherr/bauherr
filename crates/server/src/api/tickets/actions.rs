//! Decide, archive, discard, restore, and the running agent: steer, stop, restart.

use std::collections::BTreeMap;
use std::sync::Arc;
use ts_rs::TS;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use bauherr_core::decisions::DecisionError;
use bauherr_core::events::CommentRole;
use bauherr_core::limits::{MESSAGE_TEXT_MAX, NOTE_MAX, js_trim, utf16_len};
use bauherr_core::record::guard::RecordError;
use serde::Deserialize;

use super::{Acting, acting};
use crate::api::extract::{Access, Bauherr};
use crate::api::forms::{ActionResult, read_body};
use crate::engine::{Decision, EngineError};
use crate::error::{ApiError, Result};
use crate::forge_io::writer::writer_for;
use crate::mirror::OwnWrites;
use crate::requests::{
    CommentDeps, NewComment, RequestsError, comment_on_request, request_conversation,
};
use crate::state::AppState;
use crate::store::StoreError;

const STALE_SENTENCE: &str = "The ticket moved while this was open. Reload to see where it is now.";

type Answer = Result<Json<ActionResult>>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/tickets/{id}/decide", post(decide))
        .route("/tickets/{id}/archive", post(archive))
        .route("/tickets/{id}/discard", post(discard))
        .route("/tickets/{id}/restore", post(restore))
        .route("/tickets/{id}/run/steer", post(steer_run))
        .route("/tickets/{id}/run/stop", post(stop))
        .route("/tickets/{id}/run/restart", post(restart))
}

#[derive(Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
struct DecideRequest {
    ask: String,
    choice: String,
    seq: u32,
    #[ts(optional)]
    note: Option<String>,
    #[ts(optional)]
    answers: Option<BTreeMap<String, String>>,
    #[ts(optional)]
    own_answers: Option<BTreeMap<String, String>>,
    #[serde(default)]
    drop_relations: Vec<u32>,
    #[serde(default)]
    criteria: Vec<String>,
}

#[derive(Deserialize, TS)]
#[ts(export)]
struct ArchiveRequest {
    #[ts(optional)]
    reason: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TextRequest {
    pub text: String,
}

fn answered(done: std::result::Result<(), EngineError>) -> Answer {
    let sentence = match done {
        Ok(()) => return Ok(Json(ActionResult::default())),
        Err(EngineError::Decision(DecisionError::StaleDecision(_))) => STALE_SENTENCE.to_owned(),
        Err(EngineError::Decision(refusal)) => refusal.to_string(),
        Err(EngineError::NothingToStop(sentence)) => sentence,
        Err(EngineError::Store(StoreError::Record(RecordError::RecordNotFound(_)))) => {
            return Err(ApiError::NotFound);
        }
        Err(error) => return Err(ApiError::Internal(Box::new(error))),
    };
    Ok(Json(ActionResult::refused(sentence)))
}

async fn decide(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<DecideRequest>, JsonRejection>,
) -> Answer {
    let Acting { person, id, .. } = acting(&state, &access, &raw).await?;
    let given = read_body(body)?
        .filter(|given| {
            !given.ask.is_empty()
                && !given.choice.is_empty()
                && given.criteria.iter().all(|criterion| !criterion.is_empty())
        })
        .ok_or(ApiError::NotFound)?;
    let decision = Decision {
        ask: given.ask,
        choice: given.choice,
        seq: given.seq,
        note: given.note,
        answers: given.answers,
        own_answers: given.own_answers,
        drop_relations: given.drop_relations.into_iter().map(i64::from).collect(),
        criteria: given.criteria,
    };
    answered(state.engine.decide(id, &person, &decision).await)
}

#[derive(Clone, Copy)]
enum Closing {
    Archive,
    Discard,
    Restore,
}

async fn change(
    state: &AppState,
    access: &Access,
    raw: &str,
    body: std::result::Result<Json<ArchiveRequest>, JsonRejection>,
    closing: Closing,
) -> Answer {
    let Acting { person, id, .. } = acting(state, access, raw).await?;
    let given = read_body(body)?.ok_or(ApiError::NotFound)?;
    let reason = given.reason.as_deref().map(js_trim);
    if reason.is_some_and(|reason| !(1..=NOTE_MAX).contains(&utf16_len(reason))) {
        return Err(ApiError::NotFound);
    }
    answered(match closing {
        Closing::Archive => state.engine.archive(id, &person, reason).await,
        Closing::Discard => state.engine.discard(id, &person, reason).await,
        Closing::Restore => state.engine.restore(id, &person).await,
    })
}

async fn archive(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<ArchiveRequest>, JsonRejection>,
) -> Answer {
    change(&state, &access, &raw, body, Closing::Archive).await
}

async fn discard(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<ArchiveRequest>, JsonRejection>,
) -> Answer {
    change(&state, &access, &raw, body, Closing::Discard).await
}

async fn restore(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<ArchiveRequest>, JsonRejection>,
) -> Answer {
    change(&state, &access, &raw, body, Closing::Restore).await
}

async fn stop(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
) -> Answer {
    let Acting { person, id, .. } = acting(&state, &access, &raw).await?;
    answered(state.engine.stop_run(id, &person).await)
}

async fn restart(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
) -> Answer {
    let Acting { person, id, .. } = acting(&state, &access, &raw).await?;
    answered(state.engine.restart_run(id, &person).await)
}

/// The words of the owner to the running agent: a comment on the request, written to the issue.
async fn steer_run(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(raw): Path<String>,
    body: std::result::Result<Json<TextRequest>, JsonRejection>,
) -> Answer {
    let Acting {
        person,
        workspace,
        id,
    } = acting(&state, &access, &raw).await?;
    let given = read_body(body)?.ok_or(ApiError::NotFound)?;
    let text = js_trim(&given.text);
    if !(1..=MESSAGE_TEXT_MAX).contains(&utf16_len(text)) {
        return Err(ApiError::NotFound);
    }
    let comment = NewComment {
        workspace,
        record_id: id,
        conversation_id: request_conversation(&state.pool, workspace, id).await?,
        text: text.to_owned(),
        file_ids: Vec::new(),
        author: access.account.email.clone(),
        role: CommentRole::Bauherr,
        actor_id: person.id,
    };
    let writer = writer_for(
        state.pool.clone(),
        state.forges.clone(),
        state.clock.clone(),
        Arc::new(OwnWrites::new(state.pool.clone())),
    );
    let deps = CommentDeps {
        pool: &state.pool,
        writer: Some(&writer),
        clock: state.clock.as_ref(),
        keys: &state.keys,
        origin: state.config.public_url(),
    };
    match comment_on_request(&deps, &comment).await {
        Ok(()) => Ok(Json(ActionResult::default())),
        Err(RequestsError::Comment(refusal)) => {
            Ok(Json(ActionResult::refused(refusal.to_string())))
        }
        Err(error) => Err(error.into()),
    }
}
