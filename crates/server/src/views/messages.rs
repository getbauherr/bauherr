//! Conversation messages and files as the API lists them.

use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use crate::conversations::store::{CommentFile, ConversationMessage, StoredFile, list_messages};
use bauherr_core::views::iso::iso;

/// A file of a message (api.md `StoredFile`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "StoredFile")]
pub struct StoredFileView {
    pub id: i64,
    pub name: String,
    pub content_type: String,
    pub bytes: i64,
}

/// A sent file of a conversation bound to a ticket (api.md `CommentFile`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "CommentFile")]
pub struct CommentFileView {
    pub id: i64,
    pub name: String,
    pub content_type: String,
    pub bytes: i64,
    pub conversation_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "ConversationMessage")]
pub struct MessageView {
    pub id: i64,
    #[ts(type = "\"user\" | \"assistant\"")]
    pub role: String,
    pub text: String,
    pub created_at: String,
    pub files: Vec<StoredFileView>,
}

impl From<&StoredFile> for StoredFileView {
    fn from(file: &StoredFile) -> Self {
        Self {
            id: file.id,
            name: file.name.clone(),
            content_type: file.content_type.clone(),
            bytes: i64::from(file.bytes),
        }
    }
}

impl From<CommentFile> for CommentFileView {
    fn from(file: CommentFile) -> Self {
        Self {
            id: file.id,
            name: file.name,
            content_type: file.content_type,
            bytes: i64::from(file.bytes),
            conversation_id: file.conversation_id,
        }
    }
}

impl From<ConversationMessage> for MessageView {
    fn from(message: ConversationMessage) -> Self {
        Self {
            id: message.id,
            role: message.role,
            text: message.text,
            created_at: iso(&message.created_at),
            files: message.files.iter().map(Into::into).collect(),
        }
    }
}

/// The messages of a conversation, oldest first.
pub async fn messages_of(
    db: &mut PgConnection,
    conversation_id: i64,
) -> sqlx::Result<Vec<MessageView>> {
    Ok(list_messages(db, conversation_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}
