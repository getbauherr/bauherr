//! The in-app request chat: the draft ticket the model fills in, sending it as a forge issue, and the comments on
//! a request that reach the forge and the running agent.

mod actions;
mod comments;
mod error;
mod handover;
mod issue_comment;
mod send;
mod similar;
mod store;
mod turn;

pub use self::actions::{choose_type, close_request, join_existing};
pub use self::comments::{
    CommentEvent, NewComment, comments_of, find_request_conversation, load_comment_files,
    post_comment, request_conversation,
};
pub use self::error::{RequestsError, Result, is_forge_refusal};
pub use self::handover::{hand_over, mark_delivered, unseen_comments};
pub use self::issue_comment::{CommentDeps, comment_on_request, send_to_issue};
pub use self::send::{SendInput, Sent, send_request, source_of};
pub use self::similar::similar_open;
pub use self::store::{
    Draft, DraftChange, DraftStateWord, create_draft, draft_view, files_of, load_draft,
    load_draft_for_update, save_draft, start_request,
};
pub use self::turn::{Turn, take_turn};
