//! The upload address of a run picture: the token in the path is the only credential.

use axum::Json;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use bauherr_core::limits::IMAGE_MAX_BYTES;
use serde::Serialize;
use ts_rs::TS;

use crate::attachments::image::refused;
use crate::attachments::store::{check_upload, receive_upload};
use crate::error::Result;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UploadReceipt {
    pub attachment_id: i64,
    pub proof_id: Option<i64>,
}

pub(super) async fn receive(
    State(state): State<AppState>,
    Path(token): Path<String>,
    body: Body,
) -> Result<(StatusCode, Json<UploadReceipt>)> {
    let now = state.clock.now();
    check_upload(&mut *state.pool.acquire().await?, &token, now).await?;
    let bytes = to_bytes(body, IMAGE_MAX_BYTES)
        .await
        .map_err(|_| refused(413, "The image is larger than 2 MB: shrink it."))?;
    if bytes.is_empty() {
        return Err(refused(
            400,
            "The request has no body: send the file with --data-binary.",
        ));
    }
    let received = receive_upload(&state.pool, &token, &bytes, now).await?;
    Ok((
        StatusCode::CREATED,
        Json(UploadReceipt {
            attachment_id: received.attachment_id,
            proof_id: received.proof_id,
        }),
    ))
}
