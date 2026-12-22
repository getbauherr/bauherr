use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::Gitlab;
use super::wire::{
    CLOSE_REASONS, close_reason_label, comment, enc, is_bot, iso_millis, issue_ref, labels, num,
    parse_time, secs, text, truthy, usernames,
};
use crate::http::Call;
use crate::text::{Relations, parse_relations, render_relations};
use crate::types::{
    CloseReason, Comment, ForgeError, Issue, IssueRef, IssueState, NewIssue, Result,
};

fn refusal(message: &str) -> ForgeError {
    ForgeError::Rejected {
        message: message.to_owned(),
        status: 422,
    }
}

fn author_id(item: &Value) -> Option<i64> {
    item["author"]["id"].as_i64()
}

impl Gitlab {
    fn issue_path(repo: &str, number: i64) -> String {
        format!("{}/issues/{number}", Self::project(repo))
    }

    async fn edit_issue(&self, repo: &str, number: i64, body: Value) -> Result<()> {
        let call = Call::put(&Self::issue_path(repo, number), body).idempotent();
        self.http.json::<Value>(call).await?;
        Ok(())
    }

    async fn issue(&self, repo: &str, v: &Value) -> Result<Issue> {
        let (body, relations) = parse_relations(text(&v["description"]));
        let number_of = |s: &String| s.parse::<i64>().ok();
        let open = text(&v["state"]) == "opened";
        let labels = labels(&v["labels"]);
        let close_reason = (!open).then(|| {
            CLOSE_REASONS
                .into_iter()
                .find(|r| labels.contains(&close_reason_label(*r)))
                .unwrap_or(CloseReason::Completed)
        });
        Ok(Issue {
            number: num(&v["iid"]),
            url: text(&v["web_url"]).to_owned(),
            title: text(&v["title"]).to_owned(),
            body,
            state: if open {
                IssueState::Open
            } else {
                IssueState::Closed
            },
            labels,
            assignees: usernames(&v["assignees"]),
            author: text(&v["author"]["username"]).to_owned(),
            author_trusted: self.trusted(repo, author_id(v)).await?,
            author_is_bot: is_bot(&v["author"]),
            created_at: secs(text(&v["created_at"])),
            updated_at: secs(text(&v["updated_at"])),
            closed_at: v["closed_at"].as_str().map(secs),
            close_reason,
            parent: relations.parent.as_ref().and_then(number_of),
            blocked_by: relations.blocked_by.iter().filter_map(number_of).collect(),
        })
    }

    pub(super) async fn list_open_issues(&self, repo: &str) -> Result<Vec<IssueRef>> {
        let all = self
            .pages(&format!(
                "{}/issues?state=opened&per_page=100",
                Self::project(repo)
            ))
            .await?;
        Ok(all.iter().map(issue_ref).collect())
    }

    pub(super) async fn get_issue(&self, repo: &str, number: i64) -> Result<Issue> {
        let v = self.get(&Self::issue_path(repo, number)).await?;
        self.issue(repo, &v).await
    }

    pub(super) async fn poll_issues(
        &self,
        repo: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<IssueRef>> {
        let mut path = format!(
            "{}/issues?state=all&order_by=updated_at&sort=asc&per_page=100",
            Self::project(repo)
        );
        if let Some(since) = since {
            path = format!("{path}&updated_after={}", enc(&iso_millis(since)));
        }
        let all = self.pages(&path).await?;
        Ok(all.iter().map(issue_ref).collect())
    }

    pub(super) async fn list_issue_comments(
        &self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        let notes = self
            .pages(&format!(
                "{}/notes?sort=asc&order_by=created_at&per_page=100",
                Self::issue_path(repo, number)
            ))
            .await?;
        Ok(notes
            .iter()
            .filter(|n| !truthy(&n["system"]))
            .filter(|n| {
                since.is_none_or(|since| {
                    parse_time(text(&n["updated_at"])).is_some_and(|at| at >= since)
                })
            })
            .map(comment)
            .collect())
    }

    pub(super) async fn create_issue(&self, repo: &str, issue: &NewIssue) -> Result<Issue> {
        let created: Value = self
            .http
            .json(Call::post(
                &format!("{}/issues", Self::project(repo)),
                json!({
                    "title": issue.title,
                    "description": issue.body,
                    "labels": issue.labels.join(","),
                }),
            ))
            .await?;
        self.get_issue(repo, num(&created["iid"])).await
    }

    pub(super) async fn comment_on_issue(
        &self,
        repo: &str,
        number: i64,
        body: &str,
    ) -> Result<Comment> {
        let path = format!("{}/notes", Self::issue_path(repo, number));
        let note: Value = self
            .http
            .json(Call::post(&path, json!({ "body": body })))
            .await?;
        Ok(comment(&note))
    }

    pub(super) async fn update_issue_comment(
        &self,
        repo: &str,
        number: i64,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment> {
        let path = format!("{}/notes/{comment_id}", Self::issue_path(repo, number));
        let note: Value = self
            .http
            .json(Call::put(&path, json!({ "body": body })).idempotent())
            .await?;
        Ok(comment(&note))
    }

    pub(super) async fn add_labels(
        &self,
        repo: &str,
        number: i64,
        labels: &[String],
    ) -> Result<()> {
        self.edit_issue(repo, number, json!({ "add_labels": labels.join(",") }))
            .await
    }

    pub(super) async fn remove_labels(
        &self,
        repo: &str,
        number: i64,
        labels: &[String],
    ) -> Result<()> {
        self.edit_issue(repo, number, json!({ "remove_labels": labels.join(",") }))
            .await
    }

    pub(super) async fn close_issue(
        &self,
        repo: &str,
        number: i64,
        reason: CloseReason,
    ) -> Result<()> {
        let body = json!({ "state_event": "close", "add_labels": close_reason_label(reason) });
        self.edit_issue(repo, number, body).await
    }

    pub(super) async fn reopen_issue(&self, repo: &str, number: i64) -> Result<()> {
        let issue = self.get(&Self::issue_path(repo, number)).await?;
        let reasons: Vec<String> = CLOSE_REASONS.into_iter().map(close_reason_label).collect();
        let mut body = json!({ "remove_labels": reasons.join(",") });
        if text(&issue["state"]) != "opened" {
            body["state_event"] = json!("reopen");
        }
        self.edit_issue(repo, number, body).await
    }

    /// Reads the description of `number`, lets `change` edit its relations block and writes it back.
    async fn change_relations(
        &self,
        repo: &str,
        number: i64,
        change: impl FnOnce(&mut Relations) -> Result<()>,
    ) -> Result<()> {
        let issue = self.get(&Self::issue_path(repo, number)).await?;
        let description = text(&issue["description"]);
        let (_, mut relations) = parse_relations(description);
        change(&mut relations)?;
        let body = json!({ "description": render_relations(description, &relations) });
        self.edit_issue(repo, number, body).await
    }

    pub(super) async fn add_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.get(&Self::issue_path(repo, parent)).await?;
        self.change_relations(repo, child, |r| {
            if r.parent.is_some() {
                return Err(refusal("Sub issue may only have one parent"));
            }
            r.parent = Some(parent.to_string());
            Ok(())
        })
        .await
    }

    pub(super) async fn remove_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.change_relations(repo, child, |r| {
            if r.parent.as_deref() == Some(parent.to_string().as_str()) {
                r.parent = None;
            }
            Ok(())
        })
        .await
    }

    pub(super) async fn add_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        self.get(&Self::issue_path(repo, blocker)).await?;
        let blocker = blocker.to_string();
        self.change_relations(repo, number, |r| {
            if r.blocked_by.contains(&blocker) {
                return Err(refusal("already blocked"));
            }
            r.blocked_by.push(blocker);
            Ok(())
        })
        .await
    }

    pub(super) async fn remove_blocked_by(
        &self,
        repo: &str,
        number: i64,
        blocker: i64,
    ) -> Result<()> {
        let blocker = blocker.to_string();
        self.change_relations(repo, number, |r| {
            r.blocked_by.retain(|b| *b != blocker);
            Ok(())
        })
        .await
    }
}
