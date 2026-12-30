//! New conversations, messages and message files.

use axum::Json;
use axum::body::{Body, to_bytes};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use bauherr_core::limits::{FILE_MAX_BYTES, js_trim, utf16_len};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{Access, grant, may_use};
use crate::api::extract::{Session, WORKSPACE_COOKIE};
use crate::api::forms::read_body;
use crate::api::tickets::id_of;
use crate::attachments::image::refused;
use crate::auth::access::{current, workspaces_of};
use crate::auth::cookies;
use crate::conversations::files::checked_file;
use crate::conversations::store::{
    NewFile, NewMessage, append_message, conversation_workspace, create_conversation, store_file,
};
use crate::db;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::messages::StoredFileView;

const TITLE_MAX: usize = 200;
const NAME_MAX: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct IdResult {
    pub id: i64,
}

#[derive(Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub(super) struct NewConversationRequest {
    #[ts(optional)]
    workspace: Option<i64>,
    title: String,
    #[ts(optional)]
    record_id: Option<i64>,
}

#[derive(Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub(super) struct NewMessageRequest {
    text: String,
    #[serde(default)]
    file_ids: Vec<i64>,
}

pub(super) async fn create(
    State(state): State<AppState>,
    Session { account }: Session,
    headers: HeaderMap,
    body: std::result::Result<Json<NewConversationRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<IdResult>)> {
    let input = read_body(body)?.filter(|input| {
        (1..=TITLE_MAX).contains(&utf16_len(js_trim(&input.title)))
            && input.record_id.is_none_or(|id| id > 0)
    });
    let workspace = if let Some(asked) = input.as_ref().and_then(|input| input.workspace) {
        asked
    } else {
        let mine = workspaces_of(&state.pool, &account).await?;
        let slug = cookies::read(&headers, WORKSPACE_COOKIE);
        current(&mine, slug).ok_or(ApiError::NotFound)?.id
    };
    if !may_use(&state.pool, &account, workspace).await? {
        return Err(ApiError::NotFound);
    }
    let input = input.ok_or_else(|| ApiError::Invalid("Send a title.".to_owned()))?;
    if let Some(record) = input.record_id {
        let known: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM records WHERE id = $1 AND workspace_id = $2")
                .bind(record)
                .bind(workspace)
                .fetch_optional(&state.pool)
                .await?;
        known.ok_or(ApiError::NotFound)?;
    }
    let title = js_trim(&input.title);
    let id = create_conversation(&state.pool, workspace, title, input.record_id).await?;
    Ok((StatusCode::CREATED, Json(IdResult { id })))
}

/// The conversation of the path and its Workspace, when the account may use it.
async fn granted(
    state: &AppState,
    session: &Session,
    raw: &str,
    access: Access,
) -> Result<(i64, i64)> {
    let id = id_of(raw)?;
    grant(&state.pool, &session.account, id, access).await?;
    let workspace = conversation_workspace(&state.pool, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((id, workspace))
}

pub(super) async fn send(
    State(state): State<AppState>,
    session: Session,
    Path(raw): Path<String>,
    body: std::result::Result<Json<NewMessageRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<IdResult>)> {
    let (conversation_id, workspace) = granted(&state, &session, &raw, Access::All).await?;
    let input = read_body(body)?
        .filter(|input| input.file_ids.iter().all(|id| *id > 0))
        .ok_or_else(|| ApiError::Invalid("Send the text and the attached file ids.".to_owned()))?;
    let message = NewMessage {
        workspace,
        conversation_id,
        role: "user",
        text: &input.text,
        file_ids: &input.file_ids,
    };
    let id = db::transaction(&state.pool, async |conn| {
        append_message(conn, &message).await
    })
    .await?;
    Ok((StatusCode::CREATED, Json(IdResult { id })))
}

fn name_of(headers: &HeaderMap) -> String {
    let raw = headers
        .get("x-file-name")
        .and_then(|name| name.to_str().ok())
        .filter(|name| !name.is_empty())
        .unwrap_or("file");
    let mut units = 0;
    percent_decode_str(raw)
        .decode_utf8_lossy()
        .chars()
        .take_while(|character| {
            units += character.len_utf16();
            units <= NAME_MAX
        })
        .collect()
}

pub(super) async fn upload_file(
    State(state): State<AppState>,
    session: Session,
    Path(raw): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<StoredFileView>)> {
    let (conversation_id, workspace) = granted(&state, &session, &raw, Access::Files).await?;
    let bytes = to_bytes(body, FILE_MAX_BYTES)
        .await
        .map_err(|_| refused(413, "The file is larger than 10 MB: shrink it."))?;
    let declared = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let name = name_of(&headers);
    let file = NewFile {
        workspace,
        conversation_id,
        name: &name,
        content_type: checked_file(declared, &bytes)?,
        bytes: &bytes,
    };
    let stored = store_file(&state.pool, &file).await?;
    Ok((
        StatusCode::CREATED,
        Json(StoredFileView {
            id: stored.id,
            name: stored.name,
            content_type: stored.content_type,
            bytes: stored.bytes.into(),
        }),
    ))
}
