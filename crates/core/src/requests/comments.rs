use chrono::SecondsFormat;
use serde::Serialize;
use ts_rs::TS;

use crate::events::{Actor, AppEvent, CommentRole};
use crate::intake::StoredEvent;
use crate::limits::{MESSAGE_FILES_MAX, js_trim};
use crate::text::markdown::inert_block;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CommentRefused(pub String);

/// A file of a comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct CommentFileView {
    pub id: i64,
    pub conversation_id: i64,
    pub name: String,
    pub content_type: String,
}

/// A stored file with the message it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentFileRow {
    pub message_id: i64,
    pub file: CommentFileView,
}

/// A comment on a request; `id` is the id of its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RequestComment {
    pub id: i64,
    pub at: String,
    pub author: String,
    pub role: CommentRole,
    pub text: String,
    pub files: Vec<CommentFileView>,
}

/// A name and an address, for a file or a picture in a forge comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub url: String,
}

/// The refusal of a comment on a conversation that is not the request's.
pub const NOT_THE_REQUESTS_CONVERSATION: &str = "This conversation does not belong to the request.";

/// The title the conversation of a request's comments is stored and found by.
pub fn comments_title(record_id: i64) -> String {
    format!("Request {record_id} comments")
}

/// How many distinct files a comment brings, or why it is refused.
pub fn check_comment(file_ids: &[i64]) -> Result<usize, CommentRefused> {
    if file_ids.len() > MESSAGE_FILES_MAX {
        return Err(CommentRefused("Too many files in one comment.".to_owned()));
    }
    let mut distinct = file_ids.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    Ok(distinct.len())
}

/// Who a comment counts as for the event log: the Bauherr as the owner, a product owner as the reporter.
pub const fn comment_actor(role: CommentRole) -> Actor {
    match role {
        CommentRole::Bauherr => Actor::Owner,
        CommentRole::ProductOwner => Actor::Reporter,
    }
}

pub fn comment_file_url(file: &CommentFileView) -> String {
    format!(
        "/api/conversations/{}/files/{}",
        file.conversation_id, file.id
    )
}

fn comment_of(stored: &StoredEvent, files: &[CommentFileRow]) -> Option<RequestComment> {
    let AppEvent::RequestCommented {
        message_id,
        author,
        role,
        text,
        ..
    } = &stored.event
    else {
        return None;
    };
    Some(RequestComment {
        id: stored.id,
        at: stored
            .created_at
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        author: author.clone(),
        role: *role,
        text: text.clone(),
        files: files
            .iter()
            .filter(|row| row.message_id == *message_id)
            .map(|row| row.file.clone())
            .collect(),
    })
}

/// The comments of the log in order, each with its files.
pub fn comments_of(events: &[StoredEvent], files: &[CommentFileRow]) -> Vec<RequestComment> {
    events
        .iter()
        .filter_map(|stored| comment_of(stored, files))
        .collect()
}

/// The comments no run was handed yet: those after the last one a run took.
pub fn unseen_comments(events: &[StoredEvent], files: &[CommentFileRow]) -> Vec<RequestComment> {
    let given = events
        .iter()
        .filter_map(|stored| match &stored.event {
            AppEvent::RunCommentsDelivered { through, .. } => Some(*through),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    events
        .iter()
        .filter(|stored| stored.id > given)
        .filter_map(|stored| comment_of(stored, files))
        .collect()
}

/// The event that records which comments a run was handed; none when there are none.
pub fn delivered_event(run_id: &str, comments: &[RequestComment]) -> Option<AppEvent> {
    let last = comments.last()?;
    Some(AppEvent::RunCommentsDelivered {
        run_id: run_id.to_owned(),
        through: last.id,
        count: i64::try_from(comments.len()).unwrap_or(i64::MAX),
    })
}

/// The comment written to the forge for a comment of the request.
pub fn issue_comment_body(
    role: CommentRole,
    text: &str,
    files: &[Link],
    picture: Option<&Link>,
) -> String {
    let who = match role {
        CommentRole::ProductOwner => "A product owner",
        CommentRole::Bauherr => "The Bauherr",
    };
    let mut parts = vec![format!("Comment by {who} in Bauherr:")];
    let text = js_trim(text);
    if !text.is_empty() {
        parts.push(inert_block(text));
    }
    if !files.is_empty() {
        let lines: Vec<String> = files
            .iter()
            .map(|file| format!("- [{}]({})", inert_block(&file.name), file.url))
            .collect();
        parts.push(format!("Files:\n{}", lines.join("\n")));
    }
    if let Some(picture) = picture {
        parts.push(format!(
            "Picture it refers to: [{}]({})",
            inert_block(&picture.name),
            picture.url
        ));
    }
    parts.join("\n\n")
}
