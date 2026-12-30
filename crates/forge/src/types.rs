use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, ForgeError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Github,
    Gitlab,
}

impl ForgeKind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Gitlab => "GitLab",
        }
    }
}

impl fmt::Display for ForgeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueState {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseReason {
    Completed,
    NotPlanned,
    Duplicate,
}

/// One entry of a listing or poll: enough to decide whether the mirror is current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    pub number: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub number: i64,
    pub url: String,
    pub title: String,
    /// Without the relations block a forge without native relations keeps at its end.
    pub body: String,
    pub state: IssueState,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    pub author: String,
    pub author_trusted: bool,
    pub author_is_bot: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<DateTime<Utc>>,
    /// `None` while open; a closed issue without a stated reason reads `Completed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<CloseReason>,
    /// Same-repository parent only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<i64>,
    /// Same-repository blockers only, open or closed.
    #[serde(default)]
    pub blocked_by: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewIssue {
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: i64,
    pub url: String,
    pub title: String,
    pub body: String,
    pub state: PullState,
    pub head: String,
    pub base: String,
    /// Empty when the forge reports no head commit.
    pub head_sha: String,
    pub draft: bool,
    pub author: String,
    pub author_trusted: bool,
    pub author_is_bot: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    /// Issue numbers of this repository named by a closing keyword in the body, ascending.
    #[serde(default)]
    pub closes: Vec<i64>,
    /// `None` while the forge has not computed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<bool>,
    /// Only on a merged pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPullRequest {
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
}

/// A check run, commit status or pipeline job of one commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    /// `completed`, `in_progress` or another forge word for not finished.
    pub status: String,
    /// `success`, `neutral` and `skipped` pass; `None` until completed.
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Outcome of merging a commit into a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchMerge {
    /// `sha` is the branch tip afterwards; unchanged when the commit was already contained.
    Merged {
        sha: String,
    },
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    /// `owner/name`, on GitLab `group/project`.
    pub full_name: String,
    pub default_branch: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileListing {
    pub commit: String,
    /// Files only, no directories.
    pub paths: Vec<String>,
    /// The forge cut the tree short.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// What `publish_release` takes: a number on GitHub, the tag on GitLab.
    pub id: String,
    pub tag: String,
    /// The commit the tag points at.
    pub sha: String,
    pub body: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub draft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRelease {
    pub tag: String,
    pub sha: String,
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployStart {
    /// Path of the workflow file; GitLab ignores it and starts a pipeline.
    pub workflow: String,
    pub git_ref: String,
    pub inputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeploymentState {
    Success,
    Failure,
    Pending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    pub sha: String,
    /// Address of the environment.
    pub url: Option<String>,
    pub state: DeploymentState,
}

/// Remaining calls of one connection as the forge last reported them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub limit: u32,
    pub remaining: u32,
    pub reset_at: Option<DateTime<Utc>>,
    pub observed_at: DateTime<Utc>,
}

const DETAIL_CHARS: usize = 300;
const MERGE_REFUSAL_STATUSES: [u16; 3] = [405, 409, 422];

/// `message` is the display text; for an HTTP answer `{forge} {METHOD} {path} -> {status}: {detail}`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ForgeError {
    /// The rate limit is used up until `reset_at`; the wait is longer than a call sits out.
    #[error("{message}")]
    RateLimited {
        message: String,
        status: u16,
        reset_at: DateTime<Utc>,
    },
    #[error("{message}")]
    NotFound { message: String },
    /// 401, or a 403 that is not a rate limit.
    #[error("{message}")]
    Unauthorized { message: String, status: u16 },
    /// `reason` is the forge's own answer, cut to 300 characters.
    #[error("{message}")]
    MergeRefused {
        message: String,
        reason: String,
        status: Option<u16>,
    },
    /// The forge accepted the merge but has not finished it.
    #[error("{message}")]
    MergePending { message: String },
    /// A 5xx answer, or no answer at all (`status` is `None`): the forge is at fault, not the request.
    #[error("{message}")]
    Transient {
        message: String,
        status: Option<u16>,
    },
    /// Any other 4xx.
    #[error("{message}")]
    Rejected { message: String, status: u16 },
    /// An answer the client can not use: a body that does not decode, GraphQL errors, a Link to another origin.
    #[error("{message}")]
    Unexpected { message: String },
}

impl ForgeError {
    /// The error of a non-2xx answer that is not a rate limit.
    #[must_use]
    pub fn from_status(
        forge: ForgeKind,
        method: &str,
        path: &str,
        status: u16,
        detail: &str,
    ) -> Self {
        let detail: String = detail.chars().take(DETAIL_CHARS).collect();
        let message = format!("{forge} {method} {path} -> {status}: {detail}");
        match status {
            401 | 403 => Self::Unauthorized { message, status },
            404 => Self::NotFound { message },
            500.. => Self::Transient {
                message,
                status: Some(status),
            },
            _ => Self::Rejected { message, status },
        }
    }

    #[must_use]
    pub fn rate_limited(
        forge: ForgeKind,
        method: &str,
        path: &str,
        status: u16,
        wait_ms: u64,
        reset_at: DateTime<Utc>,
    ) -> Self {
        Self::RateLimited {
            message: format!("{forge} {method} {path} -> {status}: rate limited for {wait_ms} ms"),
            status,
            reset_at,
        }
    }

    /// A refusal that did not come over HTTP.
    #[must_use]
    pub fn merge_refused(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self::MergeRefused {
            message: reason.clone(),
            reason,
            status: None,
        }
    }

    /// Reads a 405, 409 or 422 answer of a merge call as a refused merge; every other error stays as it is.
    #[must_use]
    pub fn into_merge_refusal(self) -> Self {
        match self {
            Self::Rejected { message, status } if MERGE_REFUSAL_STATUSES.contains(&status) => {
                let reason = message
                    .split_once(&format!(" -> {status}: "))
                    .map_or_else(|| message.clone(), |(_, detail)| detail.to_owned());
                Self::MergeRefused {
                    message,
                    reason,
                    status: Some(status),
                }
            }
            other => other,
        }
    }
}
