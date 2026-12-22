//! Forge answers as mirror rows, and the small time rules of the poll.

use bauherr_core::intake::{ItemKind, ItemState};
use bauherr_core::limits::utf16_prefix;
use bauherr_forge::{Check, Comment, Issue, IssueState, PullRequest, PullState};
use chrono::{DateTime, TimeDelta, Utc};

const ERROR_TEXT_MAX: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub kind: ItemKind,
    pub number: i64,
    pub title: String,
    pub body: String,
    pub state: ItemState,
    pub author: String,
    pub author_trusted: bool,
    pub author_is_bot: bool,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub url: String,
    pub forge_created_at: DateTime<Utc>,
    pub forge_updated_at: DateTime<Utc>,
    pub forge_closed_at: Option<DateTime<Utc>>,
    pub head_sha: Option<String>,
    pub head_ref: Option<String>,
    pub base_ref: Option<String>,
    pub merge_sha: Option<String>,
    pub closes: Vec<i64>,
    pub draft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRow {
    pub forge_id: String,
    pub author: String,
    pub body: String,
    pub forge_created_at: DateTime<Utc>,
    pub forge_updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub sha: String,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
    pub forge_updated_at: Option<DateTime<Utc>>,
}

pub fn item_from_issue(issue: &Issue) -> ItemRow {
    ItemRow {
        kind: ItemKind::Issue,
        number: issue.number,
        title: issue.title.clone(),
        body: issue.body.clone(),
        state: match issue.state {
            IssueState::Open => ItemState::Open,
            IssueState::Closed => ItemState::Closed,
        },
        author: issue.author.clone(),
        author_trusted: issue.author_trusted,
        author_is_bot: issue.author_is_bot,
        labels: issue.labels.clone(),
        assignees: issue.assignees.clone(),
        url: issue.url.clone(),
        forge_created_at: issue.created_at,
        forge_updated_at: issue.updated_at,
        forge_closed_at: issue.closed_at,
        head_sha: None,
        head_ref: None,
        base_ref: None,
        merge_sha: None,
        closes: Vec::new(),
        draft: false,
    }
}

pub fn item_from_pull(pull: &PullRequest) -> ItemRow {
    ItemRow {
        kind: ItemKind::Pr,
        number: pull.number,
        title: pull.title.clone(),
        body: pull.body.clone(),
        state: match pull.state {
            PullState::Open => ItemState::Open,
            PullState::Closed => ItemState::Closed,
            PullState::Merged => ItemState::Merged,
        },
        author: pull.author.clone(),
        author_trusted: pull.author_trusted,
        author_is_bot: pull.author_is_bot,
        labels: pull.labels.clone(),
        assignees: pull.assignees.clone(),
        url: pull.url.clone(),
        forge_created_at: pull.created_at,
        forge_updated_at: pull.updated_at,
        forge_closed_at: pull.closed_at,
        head_sha: Some(pull.head_sha.clone()),
        head_ref: Some(pull.head.clone()),
        base_ref: Some(pull.base.clone()),
        merge_sha: pull.merge_sha.clone(),
        closes: pull.closes.clone(),
        draft: pull.draft,
    }
}

pub fn comment_row(comment: &Comment) -> CommentRow {
    CommentRow {
        forge_id: comment.id.clone(),
        author: comment.author.clone(),
        body: comment.body.clone(),
        forge_created_at: comment.created_at,
        forge_updated_at: comment.updated_at,
    }
}

pub fn check_row(sha: &str, check: &Check) -> CheckRow {
    CheckRow {
        sha: sha.to_owned(),
        name: check.name.clone(),
        status: check.status.clone(),
        conclusion: check.conclusion.clone(),
        url: check.url.clone(),
        forge_updated_at: check.started_at,
    }
}

/// The first `limit` changes, plus every further one that shares the time of the last taken: a cursor at that
/// time then skips nothing. `true` when changes are left over. The changes come oldest first.
pub fn take_batch<T>(
    changes: &[T],
    limit: usize,
    updated_at: impl Fn(&T) -> DateTime<Utc>,
) -> (&[T], bool) {
    let Some(last) = limit.checked_sub(1).and_then(|at| changes.get(at)) else {
        return (changes, false);
    };
    if changes.len() <= limit {
        return (changes, false);
    }
    let cut = updated_at(last);
    let end = changes
        .iter()
        .rposition(|change| updated_at(change) == cut)
        .map_or(limit, |at| at + 1);
    (&changes[..end], end < changes.len())
}

pub fn lookback_from(cursor: DateTime<Utc>, hours: i64) -> DateTime<Utc> {
    cursor - TimeDelta::hours(hours)
}

pub fn is_due(last: Option<DateTime<Utc>>, now: DateTime<Utc>, every: TimeDelta) -> bool {
    last.is_none_or(|last| now - last >= every)
}

pub fn later_of(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
        (a, b) => a.or(b),
    }
}

/// The message of an error, cut to 1000 characters.
pub fn error_text(error: &dyn std::fmt::Display) -> String {
    utf16_prefix(&error.to_string(), ERROR_TEXT_MAX).to_owned()
}
