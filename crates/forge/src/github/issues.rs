use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};

use super::Github;
use super::wire::{WireComment, WireIssue, enc};
use crate::http::Call;
use crate::types::{CloseReason, Comment, ForgeError, Issue, IssueRef, NewIssue, Result};

fn since_param(since: DateTime<Utc>) -> String {
    since.to_rfc3339_opts(SecondsFormat::Secs, true)
}

impl Github {
    async fn issue(&self, repo: &str, number: i64) -> Result<WireIssue> {
        self.http
            .json(Call::get(&format!("/repos/{repo}/issues/{number}")))
            .await
    }

    pub(super) async fn list_open_issues(&self, repo: &str) -> Result<Vec<IssueRef>> {
        let issues: Vec<WireIssue> = self
            .http
            .pages(
                &format!("/repos/{repo}/issues?state=open&per_page=100"),
                None,
            )
            .await?;
        Ok(issues
            .iter()
            .filter(|i| i.is_issue())
            .map(WireIssue::issue_ref)
            .collect())
    }

    pub(super) async fn get_issue(&self, repo: &str, number: i64) -> Result<Issue> {
        let blocked_by =
            format!("/repos/{repo}/issues/{number}/dependencies/blocked_by?per_page=100");
        let blockers = self.http.pages::<WireIssue>(&blocked_by, None);
        let (issue, blockers) = tokio::try_join!(self.issue(repo, number), blockers)?;
        Ok(issue.into_issue(repo, &blockers))
    }

    pub(super) async fn poll_issues(
        &self,
        repo: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<IssueRef>> {
        let from = since.map_or_else(String::new, |s| format!("&since={}", enc(&since_param(s))));
        let issues: Vec<WireIssue> = self
            .http
            .pages(
                &format!(
                    "/repos/{repo}/issues?state=all&sort=updated&direction=asc&per_page=100{from}"
                ),
                None,
            )
            .await?;
        Ok(issues
            .iter()
            .filter(|i| i.is_issue())
            .map(WireIssue::issue_ref)
            .collect())
    }

    pub(super) async fn list_issue_comments(
        &self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        let from = since.map_or_else(String::new, |s| format!("&since={}", enc(&since_param(s))));
        let comments: Vec<WireComment> = self
            .http
            .pages(
                &format!("/repos/{repo}/issues/{number}/comments?per_page=100{from}"),
                None,
            )
            .await?;
        Ok(comments
            .into_iter()
            .map(WireComment::into_comment)
            .collect())
    }

    pub(super) async fn create_issue(&self, repo: &str, issue: NewIssue) -> Result<Issue> {
        let created: WireIssue = self
            .http
            .json(Call::post(
                &format!("/repos/{repo}/issues"),
                json!({"title": issue.title, "body": issue.body, "labels": issue.labels}),
            ))
            .await?;
        self.get_issue(repo, created.number).await
    }

    pub(super) async fn comment_on_issue(
        &self,
        repo: &str,
        number: i64,
        body: &str,
    ) -> Result<Comment> {
        let comment: WireComment = self
            .http
            .json(Call::post(
                &format!("/repos/{repo}/issues/{number}/comments"),
                json!({"body": body}),
            ))
            .await?;
        Ok(comment.into_comment())
    }

    pub(super) async fn update_issue_comment(
        &self,
        repo: &str,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment> {
        let comment: WireComment = self
            .http
            .json(
                Call::patch(
                    &format!("/repos/{repo}/issues/comments/{comment_id}"),
                    json!({"body": body}),
                )
                .idempotent(),
            )
            .await?;
        Ok(comment.into_comment())
    }

    pub(super) async fn add_labels(
        &self,
        repo: &str,
        number: i64,
        labels: &[String],
    ) -> Result<()> {
        self.http
            .send(
                Call::post(
                    &format!("/repos/{repo}/issues/{number}/labels"),
                    json!({"labels": labels}),
                )
                .idempotent(),
            )
            .await?;
        Ok(())
    }

    pub(super) async fn remove_labels(
        &self,
        repo: &str,
        number: i64,
        labels: &[String],
    ) -> Result<()> {
        for label in labels {
            let path = format!("/repos/{repo}/issues/{number}/labels/{}", enc(label));
            match self.http.send(Call::delete(&path).idempotent()).await {
                Ok(_) | Err(ForgeError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn patch_issue(&self, repo: &str, number: i64, body: Value) -> Result<()> {
        self.http
            .send(Call::patch(&format!("/repos/{repo}/issues/{number}"), body).idempotent())
            .await?;
        Ok(())
    }

    pub(super) async fn close_issue(
        &self,
        repo: &str,
        number: i64,
        reason: CloseReason,
    ) -> Result<()> {
        let state_reason = serde_json::to_value(reason).map_err(|e| ForgeError::Unexpected {
            message: e.to_string(),
        })?;
        self.patch_issue(
            repo,
            number,
            json!({"state": "closed", "state_reason": state_reason}),
        )
        .await
    }

    pub(super) async fn reopen_issue(&self, repo: &str, number: i64) -> Result<()> {
        self.patch_issue(repo, number, json!({"state": "open"}))
            .await
    }

    pub(super) async fn add_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        let id = self.issue(repo, child).await?.id;
        self.http
            .send(Call::post(
                &format!("/repos/{repo}/issues/{parent}/sub_issues"),
                json!({"sub_issue_id": id}),
            ))
            .await?;
        Ok(())
    }

    pub(super) async fn remove_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        let id = self.issue(repo, child).await?.id;
        self.http
            .send(
                Call::delete(&format!("/repos/{repo}/issues/{parent}/sub_issue"))
                    .body(json!({"sub_issue_id": id})),
            )
            .await?;
        Ok(())
    }

    pub(super) async fn add_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        let id = self.issue(repo, blocker).await?.id;
        self.http
            .send(Call::post(
                &format!("/repos/{repo}/issues/{number}/dependencies/blocked_by"),
                json!({"issue_id": id}),
            ))
            .await?;
        Ok(())
    }

    pub(super) async fn remove_blocked_by(
        &self,
        repo: &str,
        number: i64,
        blocker: i64,
    ) -> Result<()> {
        let id = self.issue(repo, blocker).await?.id;
        self.http
            .send(Call::delete(&format!(
                "/repos/{repo}/issues/{number}/dependencies/blocked_by/{id}"
            )))
            .await?;
        Ok(())
    }
}
