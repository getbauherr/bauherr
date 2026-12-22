//! Conversations, their messages and the files attached to them.

use bauherr_core::limits::{MESSAGE_FILES_MAX, MESSAGE_TEXT_MAX, js_trim, text_len};
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgExecutor, PgPool};

use crate::attachments::image::refused;
use crate::db::transaction;
use crate::error::ApiError;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredFile {
    pub id: i64,
    pub name: String,
    pub content_type: String,
    #[sqlx(rename = "byte_size")]
    pub bytes: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationMessage {
    pub id: i64,
    pub role: String,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub files: Vec<StoredFile>,
}

#[derive(Debug, Clone)]
pub struct NewFile<'a> {
    pub workspace: i64,
    pub conversation_id: i64,
    pub name: &'a str,
    pub content_type: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone)]
pub struct NewMessage<'a> {
    pub workspace: i64,
    pub conversation_id: i64,
    pub role: &'a str,
    pub text: &'a str,
    pub file_ids: &'a [i64],
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FileContent {
    pub name: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

/// A file of a message in a conversation bound to a record.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CommentFile {
    pub id: i64,
    pub conversation_id: i64,
    pub name: String,
    pub content_type: String,
    #[sqlx(rename = "byte_size")]
    pub bytes: i32,
}

pub async fn create_conversation(
    db: impl PgExecutor<'_>,
    workspace: i64,
    title: &str,
    record_id: Option<i64>,
) -> Result<i64, sqlx::Error> {
    let (id,) = sqlx::query_as(
        "INSERT INTO conversations (workspace_id, title, record_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(workspace)
    .bind(title)
    .bind(record_id)
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn conversation_workspace(
    db: impl PgExecutor<'_>,
    id: i64,
) -> Result<Option<i64>, sqlx::Error> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT workspace_id FROM conversations WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(row.map(|(workspace,)| workspace))
}

pub async fn conversation_record(
    db: impl PgExecutor<'_>,
    id: i64,
) -> Result<Option<i64>, sqlx::Error> {
    let row: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT record_id FROM conversations WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(row.and_then(|(record,)| record))
}

/// Stores a file not yet attached to a message. The caller has run `files::checked_file`.
pub async fn store_file(
    db: impl PgExecutor<'_>,
    file: &NewFile<'_>,
) -> Result<StoredFile, sqlx::Error> {
    let size =
        i32::try_from(file.bytes.len()).map_err(|error| sqlx::Error::Encode(Box::new(error)))?;
    let (id,) = sqlx::query_as(
        "INSERT INTO conversation_files (workspace_id, conversation_id, name, content_type, byte_size, content)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(file.workspace)
    .bind(file.conversation_id)
    .bind(file.name)
    .bind(file.content_type)
    .bind(size)
    .bind(file.bytes)
    .fetch_one(db)
    .await?;
    Ok(StoredFile {
        id,
        name: file.name.to_owned(),
        content_type: file.content_type.to_owned(),
        bytes: size,
    })
}

async fn attach(
    db: &mut PgConnection,
    message: &NewMessage<'_>,
    message_id: i64,
) -> Result<(), ApiError> {
    if message.file_ids.is_empty() {
        return Ok(());
    }
    let attached: Vec<(i64,)> = sqlx::query_as(
        "UPDATE conversation_files SET message_id = $1, updated_at = now()
         WHERE conversation_id = $2 AND message_id IS NULL AND id = ANY($3) RETURNING id",
    )
    .bind(message_id)
    .bind(message.conversation_id)
    .bind(message.file_ids)
    .fetch_all(db)
    .await?;
    let mut distinct = message.file_ids.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    if attached.len() != distinct.len() {
        return Err(refused(409, "An attached file is unknown or already sent."));
    }
    Ok(())
}

/// Appends a message and claims its files in one transaction.
pub async fn append_message(pool: &PgPool, message: &NewMessage<'_>) -> Result<i64, ApiError> {
    if text_len(message.text) > MESSAGE_TEXT_MAX {
        return Err(refused(413, "The message is too long."));
    }
    if message.file_ids.len() > MESSAGE_FILES_MAX {
        return Err(refused(413, "Too many files in one message."));
    }
    if js_trim(message.text).is_empty() && message.file_ids.is_empty() {
        return Err(refused(400, "The message is empty."));
    }
    transaction(pool, async |tx: &mut PgConnection| {
        let (id,) = sqlx::query_as(
            "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text)
             VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(message.workspace)
        .bind(message.conversation_id)
        .bind(message.role)
        .bind(message.text)
        .fetch_one(&mut *tx)
        .await?;
        attach(tx, message, id).await?;
        Ok(id)
    })
    .await
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: i64,
    role: String,
    text: String,
    created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct AttachedRow {
    message_id: i64,
    #[sqlx(flatten)]
    file: StoredFile,
}

/// The messages oldest first, each with the files attached to it.
pub async fn list_messages(
    db: &mut PgConnection,
    conversation_id: i64,
) -> Result<Vec<ConversationMessage>, sqlx::Error> {
    let messages: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, text, created_at FROM conversation_messages
         WHERE conversation_id = $1 ORDER BY id",
    )
    .bind(conversation_id)
    .fetch_all(&mut *db)
    .await?;
    let files: Vec<AttachedRow> = sqlx::query_as(
        "SELECT id, message_id, name, content_type, byte_size FROM conversation_files
         WHERE conversation_id = $1 AND message_id IS NOT NULL ORDER BY id",
    )
    .bind(conversation_id)
    .fetch_all(db)
    .await?;
    Ok(messages
        .into_iter()
        .map(|message| ConversationMessage {
            files: files
                .iter()
                .filter(|row| row.message_id == message.id)
                .map(|row| row.file.clone())
                .collect(),
            id: message.id,
            role: message.role,
            text: message.text,
            created_at: message.created_at,
        })
        .collect())
}

/// A file of the conversation, sent or not.
pub async fn read_file(
    db: impl PgExecutor<'_>,
    conversation_id: i64,
    file_id: i64,
) -> Result<Option<FileContent>, sqlx::Error> {
    sqlx::query_as(
        "SELECT name, content_type, content FROM conversation_files
         WHERE id = $1 AND conversation_id = $2 AND content IS NOT NULL",
    )
    .bind(file_id)
    .bind(conversation_id)
    .fetch_optional(db)
    .await
}

/// Sent files of the conversations bound to the record.
pub async fn comment_files_of(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> Result<Vec<CommentFile>, sqlx::Error> {
    sqlx::query_as(
        "SELECT f.id, f.conversation_id, f.name, f.content_type, f.byte_size
         FROM conversation_files f JOIN conversations c ON c.id = f.conversation_id
         WHERE c.record_id = $1 AND f.message_id IS NOT NULL ORDER BY f.id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await
}

/// One sent file of a conversation bound to the record.
pub async fn comment_file_of(
    db: impl PgExecutor<'_>,
    record_id: i64,
    file_id: i64,
) -> Result<Option<FileContent>, sqlx::Error> {
    sqlx::query_as(
        "SELECT f.name, f.content_type, f.content
         FROM conversation_files f JOIN conversations c ON c.id = f.conversation_id
         WHERE f.id = $1 AND c.record_id = $2 AND f.message_id IS NOT NULL AND f.content IS NOT NULL",
    )
    .bind(file_id)
    .bind(record_id)
    .fetch_optional(db)
    .await
}
