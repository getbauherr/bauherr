use serde_json::{Value, json};

use super::wire::text;
use super::{Gitlab, unexpected};
use crate::http::Call;
use crate::types::{
    BranchMerge, ForgeError, ForgeKind, NewPullRequest, PullRequest, PullState, Result,
};

/// Waits between two reads of a merge request that is accepted but not yet merged.
const MERGE_POLL_MS: [u64; 6] = [500, 1000, 2000, 4000, 8000, 15000];
/// Waits between two reads of the temporary request of a train merge while GitLab still checks it.
const TRAIN_STATUS_POLL_MS: [u64; 5] = [0, 500, 1000, 2000, 4000];
const UNSETTLED_STATUSES: [&str; 3] = ["checking", "unchecked", "preparing"];
const CONFLICT_STATUSES: [&str; 3] = ["conflict", "broken_status", "cannot_be_merged"];
const TRAIN_REFUSAL_STATUSES: [u16; 3] = [405, 406, 422];
const SHA_PREFIX: usize = 12;

fn detailed_status(mr: &Value) -> &str {
    let detailed = &mr["detailed_merge_status"];
    text(if detailed.is_null() {
        &mr["merge_status"]
    } else {
        detailed
    })
}

fn prefix(sha: &str, chars: usize) -> String {
    sha.chars().take(chars).collect()
}

fn train_refusal(number: i64, branch: &str, detailed: &str, refused: &ForgeError) -> ForgeError {
    let detail = format!(
        "GitLab refuses to merge the temporary train MR !{number} although it has no conflicts \
         (merge status \"{detailed}\"): {refused}. Check the project's merge settings \
         (pipelines must succeed, approvals, protected {branch}); \
         the train branch must accept merges from the bot."
    );
    let status = match refused {
        ForgeError::Rejected { status, .. } => *status,
        _ => 0,
    };
    ForgeError::from_status(
        ForgeKind::Gitlab,
        "PUT",
        &format!("merge_requests/{number}/merge"),
        status,
        &detail,
    )
}

impl Gitlab {
    /// Reads the request until it is no longer open, sleeping through `MERGE_POLL_MS`.
    async fn wait_for_merged(&self, repo: &str, number: i64) -> Result<PullRequest> {
        let mut after = self.get_pull_request(repo, number).await?;
        for ms in MERGE_POLL_MS {
            if after.state != PullState::Open {
                break;
            }
            self.sleep(ms).await;
            after = self.get_pull_request(repo, number).await?;
        }
        Ok(after)
    }

    pub(super) async fn merge_pull_request(
        &self,
        repo: &str,
        number: i64,
        expect_sha: &str,
    ) -> Result<String> {
        let before = self.get_pull_request(repo, number).await?;
        let after = if before.state == PullState::Merged {
            before
        } else {
            let project = self.get(&Self::project(repo)).await?;
            let mut body = json!({ "squash": text(&project["squash_option"]) != "never" });
            if !expect_sha.is_empty() {
                body["sha"] = json!(expect_sha);
            }
            let path = format!("{}/merge", Self::mr_path(repo, number));
            self.http
                .json::<Value>(Call::put(&path, body))
                .await
                .map_err(ForgeError::into_merge_refusal)?;
            self.wait_for_merged(repo, number).await?
        };
        if after.state == PullState::Open {
            return Err(ForgeError::MergePending {
                message: format!("GitLab accepted the merge of !{number} but it is not merged yet"),
            });
        }
        let state = format!("{:?}", after.state).to_lowercase();
        after.merge_sha.ok_or_else(|| {
            unexpected(format!(
                "GitLab PUT merge_requests/{number}/merge -> 0: merge of !{number} left no merge sha (state {state})"
            ))
        })
    }

    /// Reads the temporary request until GitLab has decided whether it merges.
    async fn settled_merge_status(&self, path: &str) -> Result<Value> {
        let mut status = Value::Null;
        for ms in TRAIN_STATUS_POLL_MS {
            if ms > 0 {
                self.sleep(ms).await;
            }
            status = self.get(path).await?;
            if !UNSETTLED_STATUSES.contains(&detailed_status(&status)) {
                break;
            }
        }
        Ok(status)
    }

    async fn drop_temporary(&self, repo: &str, number: i64, branch: &str) -> Result<()> {
        let _ = self.close_merge_request(repo, number).await;
        self.delete_branch(repo, branch).await
    }

    /// Merges the temporary request unless it conflicts; `None` is a conflict, cleaned up.
    async fn merge_temporary(
        &self,
        repo: &str,
        temp: &str,
        mr: &PullRequest,
        branch: &str,
        head_sha: &str,
    ) -> Result<Option<()>> {
        let path = Self::mr_path(repo, mr.number);
        let status = self.settled_merge_status(&path).await?;
        let detailed = detailed_status(&status);
        if UNSETTLED_STATUSES.contains(&detailed) {
            return Err(ForgeError::MergePending {
                message: format!(
                    "GitLab has not finished checking whether !{} merges into {branch}",
                    mr.number
                ),
            });
        }
        if status["has_conflicts"] == json!(true) || CONFLICT_STATUSES.contains(&detailed) {
            self.drop_temporary(repo, mr.number, temp).await?;
            return Ok(None);
        }
        let body = json!({ "squash": false, "should_remove_source_branch": true, "sha": head_sha });
        match self
            .http
            .json::<Value>(Call::put(&format!("{path}/merge"), body))
            .await
        {
            Err(refused @ ForgeError::Rejected { status, .. })
                if TRAIN_REFUSAL_STATUSES.contains(&status) =>
            {
                Err(train_refusal(mr.number, branch, detailed, &refused))
            }
            Err(e) => Err(e),
            Ok(_) => Ok(Some(())),
        }
    }

    pub(super) async fn merge_into_branch(
        &self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge> {
        let Some(tip) = self.get_branch(repo, branch).await? else {
            return Err(ForgeError::NotFound {
                message: format!("no branch {branch}"),
            });
        };
        if self.is_ancestor(repo, head_sha, &tip.sha).await? {
            return Ok(BranchMerge::Merged { sha: tip.sha });
        }
        let temp = format!("{branch}-merge-{}", prefix(head_sha, SHA_PREFIX));
        self.delete_branch(repo, &temp).await?;
        self.create_branch(repo, &temp, head_sha).await?;
        let mr = self
            .open_pull_request(
                repo,
                &NewPullRequest {
                    title: format!("bauherr train: merge {} into {branch}", prefix(head_sha, 7)),
                    body: String::new(),
                    head: temp.clone(),
                    base: branch.to_owned(),
                },
            )
            .await?;
        match self
            .merge_temporary(repo, &temp, &mr, branch, head_sha)
            .await
        {
            Ok(Some(())) => {}
            Ok(None) => return Ok(BranchMerge::Conflict),
            Err(e) => {
                self.drop_temporary(repo, mr.number, &temp).await?;
                return Err(e);
            }
        }
        let after = self.wait_for_merged(repo, mr.number).await?;
        let Some(sha) = after.merge_sha.filter(|_| after.state == PullState::Merged) else {
            return Err(ForgeError::MergePending {
                message: format!(
                    "GitLab accepted the train merge of !{} but it is not merged yet",
                    mr.number
                ),
            });
        };
        self.delete_branch(repo, &temp).await?;
        Ok(BranchMerge::Merged { sha })
    }
}
