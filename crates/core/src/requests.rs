//! The in-app request chat: a draft ticket the model fills in, the question rounds, sending it to the forge, and
//! comments on a request.

mod comments;
mod draft;
mod fields;
mod questions;
mod reply;
mod send;
mod similar;
mod turn;

pub use comments::{
    CommentFileRow, CommentFileView, CommentRefused, Link, NOT_THE_REQUESTS_CONVERSATION,
    RequestComment, check_comment, comment_actor, comment_file_url, comments_of, comments_title,
    delivered_event, issue_comment_body, unseen_comments,
};
pub use draft::{DraftData, DraftFile, DraftState, DraftView, Similar, draft_view, empty_draft};
pub use fields::{
    FIELDS, FieldSpec, Fields, MAX_QUESTIONS_PER_ROUND, MAX_ROUNDS, Readiness, field_keys, fields,
    readiness, type_word,
};
pub use questions::{
    RequestQuestion, accept_round, problem_first, problem_question, read_question, still_missing,
};
pub use reply::{ModelReply, RETRY_LINE, context_of, parse_reply};
pub use send::{
    author_words, body_of, choose_type, ensure_open, join_comment, reference_of, request_source,
    sendable_type, title_of,
};
pub use similar::{SimilarItem, similar_open};
pub use turn::{
    Asked, CLOSED_TURN, OUT_OF_QUESTIONS, apply, checked, offer, offer_text, offers_similar,
    system_of, turn_content,
};

/// A refusal the owner or the model can read: the sentence is the message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    QuestionsRefused(String),
}
