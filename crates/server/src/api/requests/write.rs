//! The `POST` rows of the request area: start a request, the turns of its chat, comments on a sent one.

use std::sync::Arc;
use ts_rs::TS;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bauherr_core::events::CommentRole;
use bauherr_core::limits::{MESSAGE_FILES_MAX, MESSAGE_TEXT_MAX, utf16_len};
use bauherr_core::record::schema::RecordType;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{REQUEST_PRODUCT_COOKIE, granted, opened, positive, readable_products};
use crate::api::extract::{Account, ProductOwner, Role, Session, WORKSPACE_COOKIE};
use crate::auth::access::{current, may_open_request, workspaces_of};
use crate::auth::cookies::{self, SetCookie};
use crate::error::{ApiError, Result};
use crate::forge_io::writer::{ForgeWriter, writer_for};
use crate::mirror::OwnWrites;
use crate::requests::{
    CommentDeps, NewComment, RequestsError, SendInput, Turn, choose_type, close_request,
    comment_on_request, join_existing, request_conversation, send_request, start_request,
    take_turn,
};
use crate::retro::actions::ActionResult;
use crate::state::AppState;
use crate::views::draft_state::{RequestState, request_state};

const REQUEST_PRODUCT_MAX_AGE_S: i64 = 31_536_000;
const BAD_COMMENT: &str = "Write a comment or attach a file.";

/// A forge writer as the engine has one: its own writes reach the Mirror at once.
pub fn writer(state: &AppState) -> ForgeWriter {
    writer_for(
        state.pool.clone(),
        state.forges.clone(),
        state.clock.clone(),
        Arc::new(OwnWrites::new(state.pool.clone())),
    )
}

/// The JSON body of a typed route; `otherwise` when it does not have the shape.
pub fn typed<T: DeserializeOwned>(
    body: Result<Json<T>, JsonRejection>,
    otherwise: ApiError,
) -> Result<T> {
    match body {
        Ok(Json(value)) => Ok(value),
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::Refused(
                StatusCode::PAYLOAD_TOO_LARGE,
                "The request body is too large.".to_owned(),
            ))
        }
        Err(_) => Err(otherwise),
    }
}

fn role_of(account: &Account) -> CommentRole {
    if account.role == Role::ProductOwner {
        CommentRole::ProductOwner
    } else {
        CommentRole::Bauherr
    }
}

#[derive(Deserialize, TS)]
#[ts(export)]
pub(super) struct NewDraftRequest {
    #[ts(optional)]
    workspace: Option<i64>,
    product: i64,
}

pub(super) async fn start(
    State(state): State<AppState>,
    Session { account }: Session,
    headers: HeaderMap,
    body: Result<Json<NewDraftRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>)> {
    let invalid = || ApiError::Invalid("Send the product.".to_owned());
    let request = typed(body, invalid())?;
    if request.product <= 0 {
        return Err(invalid());
    }
    let workspaces = workspaces_of(&state.pool, &account).await?;
    let workspace = request
        .workspace
        .or_else(|| {
            current(&workspaces, cookies::read(&headers, WORKSPACE_COOKIE))
                .map(|workspace| workspace.id)
        })
        .filter(|id| workspaces.iter().any(|workspace| workspace.id == *id))
        .ok_or(ApiError::NotFound)?;
    if !may_open_request(&state.pool, &account, workspace, Some(request.product)).await? {
        return Err(ApiError::NotFound);
    }
    let id = start_request(&state.pool, workspace, request.product, &account.email)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize, TS)]
#[ts(export)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(super) enum RequestAction {
    Message {
        text: String,
        #[serde(default, rename = "fileIds")]
        file_ids: Vec<i64>,
    },
    Type {
        #[serde(rename = "type")]
        kind: RecordType,
    },
    Send,
    Join,
    Close,
}

async fn perform(
    state: &AppState,
    account: &Account,
    id: i64,
    action: RequestAction,
) -> Result<(), RequestsError> {
    match action {
        RequestAction::Message { text, file_ids } => {
            let turn = Turn {
                conversation_id: id,
                text: &text,
                file_ids: &file_ids,
            };
            take_turn(
                &state.pool,
                state.llm.as_ref(),
                &state.config.pack_dir,
                &turn,
            )
            .await
        }
        RequestAction::Type { kind } => choose_type(&state.pool, id, kind).await,
        RequestAction::Join => {
            join_existing(&state.pool, &writer(state), id, role_of(account)).await
        }
        RequestAction::Close => close_request(&state.pool, id).await,
        RequestAction::Send => {
            let input = SendInput {
                conversation_id: id,
                reporter: &account.email,
                role: role_of(account),
            };
            let origin = state.config.public_url();
            send_request(&state.pool, &writer(state), &state.keys, origin, &input)
                .await
                .map(|_| ())
        }
    }
}

pub(super) async fn act(
    State(state): State<AppState>,
    Session { account }: Session,
    Path(conversation_id): Path<String>,
    body: Result<Json<RequestAction>, JsonRejection>,
) -> Result<Json<RequestState>> {
    let id = {
        let mut conn = state.pool.acquire().await?;
        granted(&mut conn, &account, &conversation_id)
            .await?
            .conversation_id
    };
    let invalid = || ApiError::Invalid("Send an action.".to_owned());
    let action = typed(body, invalid())?;
    if let RequestAction::Message { file_ids, .. } = &action
        && file_ids.iter().any(|file| *file <= 0)
    {
        return Err(invalid());
    }
    perform(&state, &account, id, action).await?;
    let mut conn = state.pool.acquire().await?;
    let draft = granted(&mut conn, &account, &conversation_id).await?;
    Ok(Json(request_state(&mut conn, &draft).await?))
}

#[derive(Deserialize, TS)]
#[ts(export)]
pub(super) struct ChooseProductRequest {
    product: i64,
}

pub(super) async fn choose_product(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    body: Result<Json<ChooseProductRequest>, JsonRejection>,
) -> Result<Response> {
    let chosen = typed(body, ApiError::NotFound)?.product;
    if !readable_products(&state.pool, &access)
        .await?
        .iter()
        .any(|product| product.id == chosen)
    {
        return Err(ApiError::NotFound);
    }
    let cookie = SetCookie {
        name: REQUEST_PRODUCT_COOKIE,
        value: &chosen.to_string(),
        path: "/",
        max_age: REQUEST_PRODUCT_MAX_AGE_S,
        http_only: false,
    };
    let cookie = cookies::set(&state.config, &cookie)?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

pub(super) async fn conversation(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    Path(record_id): Path<String>,
) -> Result<Json<Value>> {
    let (record_id, scope) = opened(&state.pool, &access.account, &record_id).await?;
    let id = request_conversation(&state.pool, scope.workspace, record_id).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommentRequest {
    conversation_id: i64,
    text: String,
    file_ids: Vec<i64>,
}

impl CommentRequest {
    fn fits(&self) -> bool {
        self.conversation_id > 0
            && utf16_len(&self.text) <= MESSAGE_TEXT_MAX
            && self.file_ids.len() <= MESSAGE_FILES_MAX
            && self.file_ids.iter().all(|file| *file > 0)
    }
}

pub(super) async fn comment(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    Path(record_id): Path<String>,
    body: Result<Json<CommentRequest>, JsonRejection>,
) -> Result<Json<ActionResult>> {
    positive(Some(&record_id)).ok_or(ApiError::NotFound)?;
    let refused = |sentence: String| {
        Ok(Json(ActionResult {
            error: Some(sentence),
        }))
    };
    let request = match typed(body, ApiError::Invalid(BAD_COMMENT.to_owned())) {
        Ok(request) if request.fits() => request,
        Ok(_) | Err(ApiError::Invalid(_)) => return refused(BAD_COMMENT.to_owned()),
        Err(other) => return Err(other),
    };
    let account = &access.account;
    let (record_id, scope) = opened(&state.pool, account, &record_id).await?;
    let comment = NewComment {
        workspace: scope.workspace,
        record_id,
        conversation_id: request.conversation_id,
        text: request.text,
        file_ids: request.file_ids,
        author: account.email.clone(),
        role: role_of(account),
        actor_id: account.id.to_string(),
    };
    let writer = writer(&state);
    let deps = CommentDeps {
        pool: &state.pool,
        writer: Some(&writer),
        clock: state.clock.as_ref(),
        keys: &state.keys,
        origin: state.config.public_url(),
    };
    match comment_on_request(&deps, &comment).await {
        Ok(()) => Ok(Json(ActionResult::default())),
        Err(RequestsError::Comment(refusal)) => refused(refusal.to_string()),
        Err(RequestsError::Api(ApiError::Refused(_, sentence) | ApiError::Invalid(sentence))) => {
            refused(sentence)
        }
        Err(other) => Err(other.into()),
    }
}
