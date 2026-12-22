use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::{Label, User, label_names, logins, trusted};
use crate::text::parse_relations;
use crate::types::{CloseReason, Comment, Issue, IssueRef, IssueState};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireIssue {
    #[serde(deserialize_with = "super::nn")]
    pub id: i64,
    #[serde(deserialize_with = "super::nn")]
    pub number: i64,
    #[serde(deserialize_with = "super::nn")]
    pub html_url: String,
    #[serde(deserialize_with = "super::nn")]
    pub title: String,
    pub body: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub state: String,
    pub state_reason: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub labels: Vec<Label>,
    #[serde(deserialize_with = "super::nn")]
    pub assignees: Vec<User>,
    pub user: Option<User>,
    #[serde(deserialize_with = "super::nn")]
    pub author_association: String,
    #[serde(deserialize_with = "super::nn")]
    pub created_at: DateTime<Utc>,
    #[serde(deserialize_with = "super::nn")]
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub parent_issue_url: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub repository_url: String,
    pub pull_request: Option<IgnoredAny>,
}

fn in_repo(url: &str, repo: &str) -> bool {
    url.to_lowercase()
        .ends_with(&format!("/repos/{repo}").to_lowercase())
}

fn parent_of(url: Option<&str>, repo: &str) -> Option<i64> {
    let url = url.filter(|u| !u.is_empty())?;
    let owner = match url.rsplit_once("/issues/") {
        Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => url,
    };
    if !in_repo(owner, repo) {
        return None;
    }
    url.rsplit('/').next()?.parse().ok()
}

impl WireIssue {
    pub fn is_issue(&self) -> bool {
        self.pull_request.is_none()
    }

    pub fn issue_ref(&self) -> IssueRef {
        IssueRef {
            number: self.number,
            updated_at: self.updated_at,
        }
    }

    fn state(&self) -> IssueState {
        if self.state == "closed" {
            IssueState::Closed
        } else {
            IssueState::Open
        }
    }

    pub fn into_issue(self, repo: &str, blockers: &[WireIssue]) -> Issue {
        let (body, relations) = parse_relations(self.body.as_deref().unwrap_or_default());
        let mut blocked_by: Vec<i64> = blockers
            .iter()
            .filter(|b| in_repo(&b.repository_url, repo))
            .map(|b| b.number)
            .collect();
        for blocker in relations.blocked_by {
            if let Ok(number) = blocker.parse() {
                blocked_by.push(number);
            }
        }
        let mut seen = Vec::new();
        blocked_by.retain(|n| {
            let fresh = !seen.contains(n);
            seen.push(*n);
            fresh
        });
        let state = self.state();
        let close_reason =
            (state == IssueState::Closed).then_some(match self.state_reason.as_deref() {
                Some("not_planned") => CloseReason::NotPlanned,
                Some("duplicate") => CloseReason::Duplicate,
                _ => CloseReason::Completed,
            });
        let user = self.user.unwrap_or_default();
        Issue {
            number: self.number,
            url: self.html_url,
            title: self.title,
            body,
            state,
            labels: label_names(self.labels),
            assignees: logins(self.assignees),
            author: user.login,
            author_trusted: trusted(&self.author_association),
            author_is_bot: user.kind == "Bot",
            created_at: self.created_at,
            updated_at: self.updated_at,
            closed_at: self.closed_at,
            close_reason,
            parent: parent_of(self.parent_issue_url.as_deref(), repo),
            blocked_by,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireComment {
    #[serde(deserialize_with = "super::nn")]
    pub id: i64,
    pub user: Option<User>,
    pub body: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl WireComment {
    pub fn into_comment(self) -> Comment {
        Comment {
            id: self.id.to_string(),
            author: self.user.unwrap_or_default().login,
            body: self.body.unwrap_or_default(),
            created_at: self.created_at,
            updated_at: self.updated_at.unwrap_or(self.created_at),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireReview {
    #[serde(deserialize_with = "super::nn")]
    pub id: i64,
    pub user: Option<User>,
    pub body: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub submitted_at: DateTime<Utc>,
}

impl WireReview {
    pub fn into_comment(self) -> Comment {
        Comment {
            id: self.id.to_string(),
            author: self.user.unwrap_or_default().login,
            body: self.body.unwrap_or_default(),
            created_at: self.submitted_at,
            updated_at: self.submitted_at,
        }
    }
}
