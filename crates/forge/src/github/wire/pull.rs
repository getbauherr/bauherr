use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::{Label, User, label_names, logins, trusted};
use crate::text::closing_issues;
use crate::types::{PullRequest, PullState};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct GitRef {
    #[serde(rename = "ref")]
    pub name: String,
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WirePull {
    pub number: i64,
    pub node_id: String,
    pub html_url: String,
    pub title: String,
    pub body: Option<String>,
    pub state: String,
    pub merged_at: Option<DateTime<Utc>>,
    pub head: GitRef,
    pub base: GitRef,
    pub draft: bool,
    pub user: Option<User>,
    pub author_association: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub labels: Vec<Label>,
    pub assignees: Vec<User>,
    pub mergeable: Option<bool>,
    pub mergeable_state: String,
    pub merge_commit_sha: Option<String>,
}

impl WirePull {
    pub fn into_pull_request(self) -> PullRequest {
        let state = if self.merged_at.is_some() {
            PullState::Merged
        } else if self.state == "closed" {
            PullState::Closed
        } else {
            PullState::Open
        };
        let mergeable = if self.mergeable == Some(false) || self.mergeable_state == "dirty" {
            Some(false)
        } else {
            self.mergeable.filter(|m| *m)
        };
        let merge_sha = self
            .merge_commit_sha
            .filter(|sha| !sha.is_empty() && self.merged_at.is_some());
        let body = self.body.unwrap_or_default();
        let user = self.user.unwrap_or_default();
        PullRequest {
            number: self.number,
            url: self.html_url,
            title: self.title,
            state,
            head: self.head.name,
            base: self.base.name,
            head_sha: self.head.sha,
            draft: self.draft,
            author: user.login,
            author_trusted: trusted(&self.author_association),
            author_is_bot: user.kind == "Bot",
            created_at: self.created_at,
            updated_at: self.updated_at,
            closed_at: self.closed_at,
            labels: label_names(self.labels),
            assignees: logins(self.assignees),
            closes: closing_issues(&body),
            body,
            mergeable,
            merge_sha,
        }
    }
}
