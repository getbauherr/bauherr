use bauherr_core::events::{AppEvent, CommentRole};
use bauherr_core::intake::StoredEvent as CoreEvent;
use bauherr_core::requests::{
    CommentFileRow, CommentFileView, CommentRefused, NOT_THE_REQUESTS_CONVERSATION, RequestComment,
    check_comment, comment_actor, comments_of as comments_from, comments_title,
};
use sqlx::{PgConnection, PgExecutor, PgPool};

use super::Result;
use crate::conversations::store::{NewMessage, append_message, create_conversation};
use crate::db;
use crate::store::events::{NewEvent, StoredEvent, append_event};

/// A comment of the owner or a product owner on a request.
#[derive(Debug, Clone)]
pub struct NewComment {
    pub workspace: i64,
    pub record_id: i64,
    pub conversation_id: i64,
    pub text: String,
    pub file_ids: Vec<i64>,
    pub author: String,
    pub role: CommentRole,
    pub actor_id: String,
}

/// The stored comment: its event and the message that carries its text and files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentEvent {
    pub event_id: i64,
    pub message_id: i64,
}

/// The conversation of the comments on the request.
pub async fn find_request_conversation(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM conversations WHERE record_id = $1 AND workspace_id = $2 AND title = $3
         ORDER BY id LIMIT 1",
    )
    .bind(record_id)
    .bind(workspace)
    .bind(comments_title(record_id))
    .fetch_optional(db)
    .await
}

/// The conversation of the comments, created when the request has none yet.
pub async fn request_conversation(
    pool: &PgPool,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<i64> {
    match find_request_conversation(pool, workspace, record_id).await? {
        Some(id) => Ok(id),
        None => {
            create_conversation(pool, workspace, &comments_title(record_id), Some(record_id)).await
        }
    }
}

/// Stores the comment as a message and a `request.commented` event, nothing else: no state changes.
pub async fn post_comment(pool: &PgPool, comment: &NewComment) -> Result<CommentEvent> {
    db::transaction(pool, async |conn: &mut PgConnection| {
        let own =
            find_request_conversation(&mut *conn, comment.workspace, comment.record_id).await?;
        if own != Some(comment.conversation_id) {
            return Err(CommentRefused(NOT_THE_REQUESTS_CONVERSATION.to_owned()).into());
        }
        let files = check_comment(&comment.file_ids)?;
        let message_id = append_message(
            conn,
            &NewMessage {
                workspace: comment.workspace,
                conversation_id: comment.conversation_id,
                role: "user",
                text: &comment.text,
                file_ids: &comment.file_ids,
            },
        )
        .await?;
        let stored = append_event(
            &mut *conn,
            comment.record_id,
            &NewEvent {
                event: AppEvent::RequestCommented {
                    message_id,
                    author: comment.author.clone(),
                    role: comment.role,
                    text: comment.text.clone(),
                    files: i64::try_from(files).unwrap_or(i64::MAX),
                },
                actor: comment_actor(comment.role),
                actor_id: Some(comment.actor_id.clone()),
            },
        )
        .await?;
        Ok(CommentEvent {
            event_id: stored.id,
            message_id,
        })
    })
    .await
}

#[derive(sqlx::FromRow)]
struct FileRow {
    id: i64,
    message_id: i64,
    conversation_id: i64,
    name: String,
    content_type: String,
}

/// The sent files of the comments of a record, with the message each belongs to.
pub async fn load_comment_files(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Vec<CommentFileRow>> {
    let rows: Vec<FileRow> = sqlx::query_as(
        "SELECT f.id, f.message_id, f.conversation_id, f.name, f.content_type
         FROM conversation_files f JOIN conversations c ON c.id = f.conversation_id
         WHERE c.record_id = $1 AND f.message_id IS NOT NULL ORDER BY f.id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| CommentFileRow {
            message_id: row.message_id,
            file: CommentFileView {
                id: row.id,
                conversation_id: row.conversation_id,
                name: row.name,
                content_type: row.content_type,
            },
        })
        .collect())
}

pub(super) fn core_events(events: &[StoredEvent]) -> Vec<CoreEvent> {
    events
        .iter()
        .map(|stored| CoreEvent {
            id: stored.id,
            created_at: stored.created_at,
            event: stored.event.clone(),
        })
        .collect()
}

/// The comments in the log, each with its files.
pub async fn comments_of(
    db: impl PgExecutor<'_>,
    record_id: i64,
    events: &[StoredEvent],
) -> sqlx::Result<Vec<RequestComment>> {
    if !events
        .iter()
        .any(|stored| matches!(stored.event, AppEvent::RequestCommented { .. }))
    {
        return Ok(Vec::new());
    }
    let files = load_comment_files(db, record_id).await?;
    Ok(comments_from(&core_events(events), &files))
}
