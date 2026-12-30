//! Conversations, files and pictures (api.md 2.5, 2.6): messages, conversation files, run pictures, the
//! upload address of a run, and the signed links of request files and pictures. A refusal of access is an
//! empty 404.

mod conversations;
mod upload;

use axum::extract::{Path, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Serialize;
use sqlx::PgPool;
use ts_rs::TS;

use super::csrf;
use super::extract::{Account, Session};
use super::tickets::id_of;
use crate::attachments::image::{AttachmentType, MOCKUP_POLICY};
use crate::auth::access::{may_open_request, workspaces_of};
use crate::conversations::store::{conversation_record, conversation_workspace, read_file};
use crate::error::{ApiError, Result};
use crate::secrets::{file_token_fits, picture_token_fits};
use crate::state::AppState;
use crate::views::attachments::read_image;
use crate::views::borrowed::find_request_conversation;
use crate::views::messages::{MessageView, messages_of};

const FILE_POLICY: &str = "sandbox; default-src 'none'; img-src 'self'";

/// The routes that need a session cookie.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/conversations", post(conversations::create))
        .route(
            "/conversations/{id}",
            get(messages).post(conversations::send),
        )
        .route("/conversations/{id}/files/{file}", get(conversation_file))
        .route("/attachments/{id}", get(attachment))
}

/// The route that takes raw bytes by session cookie: its `Origin` is checked, its content type is the file's.
pub fn raw_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/conversations/{id}/files",
            post(conversations::upload_file),
        )
        .route_layer(from_fn_with_state(state.clone(), csrf::origin_only))
}

/// The routes that carry their own signature or token.
pub fn token_routes() -> Router<AppState> {
    Router::new()
        .route("/attachments/upload/{token}", put(upload::receive))
        .route("/request-files/{id}/{file}/{token}", get(request_file))
        .route(
            "/request-pictures/{id}/{attachment}/{token}",
            get(request_picture),
        )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Messages {
    pub messages: Vec<MessageView>,
}

enum Access {
    All,
    Files,
}

/// A Bauherr or Admin who works in the Workspace.
async fn may_use(pool: &PgPool, account: &Account, workspace: i64) -> Result<bool> {
    if !account.role.is_bauherr() {
        return Ok(false);
    }
    Ok(workspaces_of(pool, account)
        .await?
        .iter()
        .any(|candidate| candidate.id == workspace))
}

/// A Product owner may use the files of the request conversation of a request they may open.
async fn may_use_files(pool: &PgPool, account: &Account, conversation: i64) -> Result<bool> {
    let Some(record) = conversation_record(pool, conversation).await? else {
        return Ok(false);
    };
    let scope: Option<(i64, i64)> =
        sqlx::query_as("SELECT workspace_id, product_id FROM records WHERE id = $1")
            .bind(record)
            .fetch_optional(pool)
            .await?;
    let Some((workspace, product)) = scope else {
        return Ok(false);
    };
    Ok(
        may_open_request(pool, account, workspace, Some(product)).await?
            && find_request_conversation(pool, workspace, record).await? == Some(conversation),
    )
}

async fn grant(pool: &PgPool, account: &Account, conversation: i64, access: Access) -> Result<()> {
    let workspace = conversation_workspace(pool, conversation)
        .await?
        .ok_or(ApiError::NotFound)?;
    let allowed =
        if account.role == super::extract::Role::ProductOwner && matches!(access, Access::Files) {
            may_use_files(pool, account, conversation).await?
        } else {
            may_use(pool, account, workspace).await?
        };
    if allowed {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

async fn messages(
    State(state): State<AppState>,
    Session { account }: Session,
    Path(raw): Path<String>,
) -> Result<Json<Messages>> {
    let id = id_of(&raw)?;
    grant(&state.pool, &account, id, Access::All).await?;
    let mut conn = state.pool.acquire().await?;
    Ok(Json(Messages {
        messages: messages_of(&mut conn, id).await?,
    }))
}

fn bytes_response(
    content_type: &str,
    policy: Option<&str>,
    disposition: &str,
    bytes: Vec<u8>,
) -> Result<Response> {
    let value = |text: &str| HeaderValue::from_str(text).map_err(|_| ApiError::NotFound);
    let mut headers = HeaderMap::new();
    let mut put = |name: HeaderName, text: &str| -> Result<()> {
        headers.insert(name, value(text)?);
        Ok(())
    };
    put(CONTENT_TYPE, content_type)?;
    put(CONTENT_LENGTH, &bytes.len().to_string())?;
    put(X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    if let Some(policy) = policy {
        put(CONTENT_SECURITY_POLICY, policy)?;
    }
    put(CONTENT_DISPOSITION, disposition)?;
    put(CACHE_CONTROL, "private, max-age=3600")?;
    Ok((headers, bytes).into_response())
}

async fn file_response(
    pool: &PgPool,
    conversation: i64,
    file: &str,
    disposition: fn(&str) -> &'static str,
) -> Result<Response> {
    let file = file.parse::<i64>().map_err(|_| ApiError::NotFound)?;
    let found = read_file(pool, conversation, file)
        .await?
        .ok_or(ApiError::NotFound)?;
    let disposition = disposition(&found.content_type);
    bytes_response(
        &found.content_type,
        Some(FILE_POLICY),
        disposition,
        found.content,
    )
}

async fn conversation_file(
    State(state): State<AppState>,
    Session { account }: Session,
    Path((raw, file)): Path<(String, String)>,
) -> Result<Response> {
    let id = id_of(&raw)?;
    grant(&state.pool, &account, id, Access::Files).await?;
    file_response(&state.pool, id, &file, |_| "inline").await
}

fn image_response(
    content_type: AttachmentType,
    bytes: Vec<u8>,
    plain_image_policy: Option<&str>,
) -> Result<Response> {
    let policy = if content_type == AttachmentType::Html {
        Some(MOCKUP_POLICY)
    } else {
        plain_image_policy
    };
    bytes_response(content_type.as_str(), policy, "inline", bytes)
}

async fn attachment(
    State(state): State<AppState>,
    session: std::result::Result<Session, ApiError>,
    Path(raw): Path<String>,
) -> Result<Response> {
    let Session { account } = session.map_err(|error| match error {
        ApiError::Internal(_) => error,
        _ => ApiError::NotFound,
    })?;
    let id = id_of(&raw)?;
    let image = read_image(&state.pool, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let allowed = if account.role == super::extract::Role::ProductOwner {
        may_open_request(&state.pool, &account, image.workspace, Some(image.product)).await?
    } else {
        may_use(&state.pool, &account, image.workspace).await?
    };
    if !allowed {
        return Err(ApiError::NotFound);
    }
    image_response(image.content_type, image.bytes, None)
}

async fn request_file(
    State(state): State<AppState>,
    Path((conversation, file, token)): Path<(String, String, String)>,
) -> Result<Response> {
    let conversation = conversation
        .parse::<i64>()
        .map_err(|_| ApiError::NotFound)?;
    let file_id = file.parse::<i64>().map_err(|_| ApiError::NotFound)?;
    if !file_token_fits(&state.keys, conversation, file_id, &token) {
        return Err(ApiError::NotFound);
    }
    let sent: Option<String> =
        sqlx::query_scalar("SELECT state FROM request_drafts WHERE conversation_id = $1")
            .bind(conversation)
            .fetch_optional(&state.pool)
            .await?;
    if sent.as_deref() != Some("sent")
        && conversation_record(&state.pool, conversation)
            .await?
            .is_none()
    {
        return Err(ApiError::NotFound);
    }
    file_response(&state.pool, conversation, &file, |content_type| {
        if content_type.starts_with("image/") {
            "inline"
        } else {
            "attachment"
        }
    })
    .await
}

async fn request_picture(
    State(state): State<AppState>,
    Path((record, attachment, token)): Path<(String, String, String)>,
) -> Result<Response> {
    let record = record.parse::<i64>().map_err(|_| ApiError::NotFound)?;
    let attachment = attachment.parse::<i64>().map_err(|_| ApiError::NotFound)?;
    if !picture_token_fits(&state.keys, record, attachment, &token) {
        return Err(ApiError::NotFound);
    }
    let image = read_image(&state.pool, attachment)
        .await?
        .ok_or(ApiError::NotFound)?;
    if image.record != record {
        return Err(ApiError::NotFound);
    }
    image_response(image.content_type, image.bytes, Some(FILE_POLICY))
}
