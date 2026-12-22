//! The conversation of a request draft as the page shows it: the messages and the draft view.

use bauherr_core::requests::{DraftData, DraftFile, DraftState, DraftView, draft_view};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use crate::api::iso;
use crate::conversations::store::{ConversationMessage, StoredFile, list_messages};

/// A message of the conversation with the files attached to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MessageView {
    pub id: i64,
    pub role: String,
    pub text: String,
    pub created_at: String,
    pub files: Vec<StoredFileView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoredFileView {
    pub id: i64,
    pub name: String,
    pub content_type: String,
    pub bytes: i32,
}

impl From<StoredFile> for StoredFileView {
    fn from(file: StoredFile) -> Self {
        Self {
            id: file.id,
            name: file.name,
            content_type: file.content_type,
            bytes: file.bytes,
        }
    }
}

impl From<ConversationMessage> for MessageView {
    fn from(message: ConversationMessage) -> Self {
        Self {
            id: message.id,
            role: message.role,
            text: message.text,
            created_at: iso(message.created_at),
            files: message.files.into_iter().map(Into::into).collect(),
        }
    }
}

/// The messages of a request conversation and its draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RequestState {
    pub messages: Vec<MessageView>,
    #[ts(type = "import(\"../../core/requests/view\").DraftView")]
    pub draft: DraftView,
}

/// A draft the person picks up again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ResumedDraft {
    pub id: i64,
    pub product: i64,
    pub messages: Vec<MessageView>,
    #[ts(type = "import(\"../../core/requests/view\").DraftView | null")]
    pub draft: Option<DraftView>,
}

/// A stored request draft.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Draft {
    pub conversation_id: i64,
    pub workspace_id: i64,
    pub product_id: i64,
    #[sqlx(try_from = "String")]
    pub state: DraftStateWord,
    #[sqlx(json)]
    pub data: DraftData,
    pub issue_number: Option<i32>,
    pub record_id: Option<i64>,
    pub created_by: String,
}

/// A draft state read from its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftStateWord(pub DraftState);

impl TryFrom<String> for DraftStateWord {
    type Error = String;

    fn try_from(word: String) -> Result<Self, String> {
        DraftState::from_word(&word)
            .map(Self)
            .ok_or_else(|| format!("unknown draft state {word}"))
    }
}

/// Borrowed from `core/requests/store.ts#loadDraft`; the requests area replaces it.
pub async fn load_draft(
    db: &mut PgConnection,
    conversation_id: i64,
) -> sqlx::Result<Option<Draft>> {
    sqlx::query_as(
        "SELECT conversation_id, workspace_id, product_id, state, data, issue_number, record_id, created_by \
         FROM request_drafts WHERE conversation_id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(db)
    .await
}

/// Borrowed from `core/requests/store.ts#filesOf`: every file of the conversation, sent or not.
async fn files_of(db: &mut PgConnection, conversation_id: i64) -> sqlx::Result<Vec<DraftFile>> {
    let rows: Vec<(i64, String, String, i32)> = sqlx::query_as(
        "SELECT id, name, content_type, byte_size FROM conversation_files \
         WHERE conversation_id = $1 ORDER BY id",
    )
    .bind(conversation_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, content_type, bytes)| DraftFile {
            id,
            name,
            content_type,
            bytes: i64::from(bytes),
        })
        .collect())
}

/// Port of `core/requests/view.ts#draftView`.
pub async fn load_draft_view(db: &mut PgConnection, draft: &Draft) -> sqlx::Result<DraftView> {
    let files = files_of(db, draft.conversation_id).await?;
    Ok(draft_view(
        draft.state.0,
        &draft.data,
        files,
        draft.issue_number.map(i64::from),
    ))
}

/// The messages and draft view of a draft; the `GET /api/requests/{id}` body.
pub async fn request_state(db: &mut PgConnection, draft: &Draft) -> sqlx::Result<RequestState> {
    let messages = list_messages(db, draft.conversation_id).await?;
    Ok(RequestState {
        messages: messages.into_iter().map(Into::into).collect(),
        draft: load_draft_view(db, draft).await?,
    })
}
