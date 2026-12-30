//! The conversation of a request draft as the page shows it: the messages and the draft view.

use bauherr_core::requests::{DraftView, draft_view};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use crate::api::iso;
use crate::conversations::store::{ConversationMessage, StoredFile, list_messages};
use crate::requests::files_of;
pub use crate::requests::{Draft, load_draft};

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
