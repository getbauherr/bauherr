use serde_json::{Value, json};

use super::Github;
use super::wire::{CombinedStatus, WireCheckRun, WirePull, WireReview, WireStatus};
use crate::http::Call;
use crate::types::{Check, Comment, ForgeError, NewPullRequest, PullRequest, Result};

const READY_MUTATION: &str =
    "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){clientMutationId}}";

impl Github {
    pub(super) async fn get_pull_request(&self, repo: &str, number: i64) -> Result<PullRequest> {
        let pull: WirePull = self
            .http
            .json(Call::get(&format!("/repos/{repo}/pulls/{number}")))
            .await?;
        Ok(pull.into_pull_request())
    }

    pub(super) async fn list_open_pull_requests(
        &self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<PullRequest>> {
        let query =
            format!("state=open&sort=updated&direction=desc&per_page={per_page}&page={page}");
        let pulls: Vec<WirePull> = self
            .http
            .json(Call::get(&format!("/repos/{repo}/pulls?{query}")))
            .await?;
        Ok(pulls.into_iter().map(WirePull::into_pull_request).collect())
    }

    pub(super) async fn open_pull_request(
        &self,
        repo: &str,
        pull: NewPullRequest,
    ) -> Result<PullRequest> {
        let opened: WirePull = self
            .http
            .json(Call::post(
                &format!("/repos/{repo}/pulls"),
                json!({
                    "title": pull.title,
                    "body": pull.body,
                    "head": pull.head,
                    "base": pull.base,
                }),
            ))
            .await?;
        Ok(opened.into_pull_request())
    }

    pub(super) async fn review_pull_request(
        &self,
        repo: &str,
        number: i64,
        body: &str,
    ) -> Result<Comment> {
        let review: WireReview = self
            .http
            .json(Call::post(
                &format!("/repos/{repo}/pulls/{number}/reviews"),
                json!({"event": "COMMENT", "body": body, "comments": []}),
            ))
            .await?;
        Ok(review.into_comment())
    }

    pub(super) async fn retarget_pull_request(
        &self,
        repo: &str,
        number: i64,
        base: &str,
    ) -> Result<()> {
        self.http
            .send(
                Call::patch(
                    &format!("/repos/{repo}/pulls/{number}"),
                    json!({"base": base}),
                )
                .idempotent(),
            )
            .await?;
        Ok(())
    }

    pub(super) async fn mark_pull_request_ready(&self, repo: &str, number: i64) -> Result<()> {
        let node_id = self.get_node_id(repo, number).await?;
        let answer: Value = self
            .http
            .json(Call::post(
                "/graphql",
                json!({"query": READY_MUTATION, "variables": {"id": node_id}}),
            ))
            .await?;
        let messages: Vec<&str> = answer
            .get("errors")
            .and_then(Value::as_array)
            .map(|errors| {
                errors
                    .iter()
                    .map(|e| e.get("message").and_then(Value::as_str).unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        if messages.is_empty() {
            Ok(())
        } else {
            Err(ForgeError::Unexpected {
                message: format!("GitHub GraphQL: {}", messages.join("; ")),
            })
        }
    }

    async fn get_node_id(&self, repo: &str, number: i64) -> Result<String> {
        let pull: WirePull = self
            .http
            .json(Call::get(&format!("/repos/{repo}/pulls/{number}")))
            .await?;
        Ok(pull.node_id)
    }

    pub(super) async fn merge_pull_request(
        &self,
        repo: &str,
        number: i64,
        expect_sha: &str,
    ) -> Result<String> {
        let mut body = json!({"merge_method": "squash"});
        if !expect_sha.is_empty() {
            body["sha"] = json!(expect_sha);
        }
        let merged: Value = self
            .http
            .json(Call::put(
                &format!("/repos/{repo}/pulls/{number}/merge"),
                body,
            ))
            .await
            .map_err(ForgeError::into_merge_refusal)?;
        Ok(merged
            .get("sha")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    }

    pub(super) async fn list_checks(&self, repo: &str, sha: &str) -> Result<Vec<Check>> {
        let runs: Vec<WireCheckRun> = self
            .http
            .pages(
                &format!("/repos/{repo}/commits/{sha}/check-runs?filter=latest&per_page=100"),
                Some("check_runs"),
            )
            .await?;
        let combined: CombinedStatus = self
            .http
            .json(Call::get(&format!(
                "/repos/{repo}/commits/{sha}/status?per_page=100"
            )))
            .await?;
        Ok(runs
            .into_iter()
            .map(WireCheckRun::into_check)
            .chain(combined.statuses.into_iter().map(WireStatus::into_check))
            .collect())
    }
}
