use bauherr_core::events::CommentRole;
use bauherr_core::record::schema::RecordType;
use bauherr_core::requests::{
    DraftData, DraftState, RequestError, choose_type as typed, ensure_open, join_comment,
};
use sqlx::PgPool;

use super::store::{Draft, DraftChange, load_draft, save_draft};
use super::{RequestsError, Result};
use crate::forge_io::writer::{ForgeWriter, ProductTarget};

async fn open_draft(pool: &PgPool, conversation_id: i64) -> Result<Draft> {
    let mut conn = pool.acquire().await?;
    let draft = load_draft(&mut conn, conversation_id)
        .await?
        .ok_or_else(|| RequestError::Invalid("This request does not exist.".to_owned()))?;
    ensure_open(draft.state.0)?;
    Ok(draft)
}

/// The person picked the type of the request: confirmed from now on, no answer or question pending.
pub async fn choose_type(pool: &PgPool, conversation_id: i64, kind: RecordType) -> Result<()> {
    let draft = open_draft(pool, conversation_id).await?;
    let data = typed(&draft.data, kind);
    let change = DraftChange {
        data: Some(&data),
        ..DraftChange::default()
    };
    Ok(save_draft(pool, conversation_id, change).await?)
}

pub async fn close_request(pool: &PgPool, conversation_id: i64) -> Result<()> {
    open_draft(pool, conversation_id).await?;
    let change = DraftChange {
        state: Some(DraftState::Closed),
        ..DraftChange::default()
    };
    Ok(save_draft(pool, conversation_id, change).await?)
}

/// Joins the open request that was offered: a comment on its issue, and the draft is finished.
pub async fn join_existing(
    pool: &PgPool,
    writer: &ForgeWriter,
    conversation_id: i64,
    role: CommentRole,
) -> Result<()> {
    let draft = open_draft(pool, conversation_id).await?;
    let Some(offer) = draft.data.offer.clone() else {
        return Err(RequestError::Invalid("There is no open request to join.".to_owned()).into());
    };
    let target = ProductTarget {
        workspace: draft.workspace_id,
        product: draft.product_id,
    };
    writer
        .comment_on_issue(target, offer.number, &join_comment(role, &draft.data))
        .await?;
    let known: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM records WHERE product_id = $1 AND source_number = $2 ORDER BY id LIMIT 1",
    )
    .bind(draft.product_id)
    .bind(i32::try_from(offer.number).unwrap_or(i32::MAX))
    .fetch_optional(pool)
    .await
    .map_err(RequestsError::from)?;
    let data = DraftData {
        joined: Some(offer.clone()),
        ..draft.data
    };
    let change = DraftChange {
        state: Some(DraftState::Joined),
        data: Some(&data),
        issue_number: Some(offer.number),
        record_id: known,
    };
    Ok(save_draft(pool, conversation_id, change).await?)
}
