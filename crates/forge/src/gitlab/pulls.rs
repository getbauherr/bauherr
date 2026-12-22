use serde_json::{Value, json};

use super::Gitlab;
use super::wire::{
    check, comment, enc, id_text, is_bot, labels, list, maybe_text, num, secs, text, truthy,
    usernames,
};
use crate::http::Call;
use crate::text::closing_issues;
use crate::types::{Check, Comment, NewPullRequest, PullRequest, PullState, Result};

const PIPELINE_PENDING: [&str; 6] = [
    "created",
    "waiting_for_resource",
    "preparing",
    "pending",
    "running",
    "scheduled",
];
const DRAFT_PREFIXES: [&str; 3] = ["[draft]", "(draft)", "draft:"];

fn mergeable(mr: &Value) -> Option<bool> {
    if mr["has_conflicts"] == json!(true) {
        return Some(false);
    }
    let unsettled = matches!(text(&mr["detailed_merge_status"]), "checking" | "unchecked");
    (mr["has_conflicts"] == json!(false) && !unsettled).then_some(true)
}

fn state(mr: &Value) -> PullState {
    match text(&mr["state"]) {
        "merged" => PullState::Merged,
        "opened" => PullState::Open,
        _ => PullState::Closed,
    }
}

/// The merge commit of a merged request: the merge commit, else the squash commit, else the head.
fn merge_sha(mr: &Value) -> Option<String> {
    let sha = maybe_text(&mr["merge_commit_sha"])
        .or_else(|| maybe_text(&mr["squash_commit_sha"]))
        .or_else(|| maybe_text(&mr["sha"]))?;
    (!sha.is_empty()).then(|| sha.to_owned())
}

/// The title without a leading draft marker.
fn without_draft_marker(title: &str) -> &str {
    let t = title.trim_start();
    for prefix in DRAFT_PREFIXES {
        if let Some(head) = t.get(..prefix.len())
            && head.eq_ignore_ascii_case(prefix)
        {
            return t[prefix.len()..].trim_start();
        }
    }
    title
}

impl Gitlab {
    pub(super) fn mr_path(repo: &str, number: i64) -> String {
        format!("{}/merge_requests/{number}", Self::project(repo))
    }

    pub(super) async fn pull(&self, repo: &str, mr: &Value) -> Result<PullRequest> {
        let state = state(mr);
        let ended = if mr["closed_at"].is_null() {
            &mr["merged_at"]
        } else {
            &mr["closed_at"]
        };
        let draft = if mr["draft"].is_null() {
            &mr["work_in_progress"]
        } else {
            &mr["draft"]
        };
        Ok(PullRequest {
            number: num(&mr["iid"]),
            url: text(&mr["web_url"]).to_owned(),
            title: text(&mr["title"]).to_owned(),
            body: text(&mr["description"]).to_owned(),
            state,
            head: text(&mr["source_branch"]).to_owned(),
            base: text(&mr["target_branch"]).to_owned(),
            head_sha: text(&mr["sha"]).to_owned(),
            draft: truthy(draft),
            author: text(&mr["author"]["username"]).to_owned(),
            author_trusted: self.trusted(repo, mr["author"]["id"].as_i64()).await?,
            author_is_bot: is_bot(&mr["author"]),
            created_at: secs(text(&mr["created_at"])),
            updated_at: secs(text(&mr["updated_at"])),
            closed_at: ended.as_str().map(secs),
            labels: labels(&mr["labels"]),
            assignees: usernames(&mr["assignees"]),
            closes: closing_issues(text(&mr["description"])),
            mergeable: mergeable(mr),
            merge_sha: if state == PullState::Merged {
                merge_sha(mr)
            } else {
                None
            },
        })
    }

    pub(super) async fn get_pull_request(&self, repo: &str, number: i64) -> Result<PullRequest> {
        let mr = self.get(&Self::mr_path(repo, number)).await?;
        self.pull(repo, &mr).await
    }

    pub(super) async fn open_pull_request(
        &self,
        repo: &str,
        pull: &NewPullRequest,
    ) -> Result<PullRequest> {
        let mr: Value = self
            .http
            .json(Call::post(
                &format!("{}/merge_requests", Self::project(repo)),
                json!({
                    "title": pull.title,
                    "description": pull.body,
                    "source_branch": pull.head,
                    "target_branch": pull.base,
                }),
            ))
            .await?;
        self.pull(repo, &mr).await
    }

    pub(super) async fn list_open_pull_requests(
        &self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<PullRequest>> {
        let path = format!(
            "{}/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page={per_page}&page={page}",
            Self::project(repo)
        );
        let merges = self.get(&path).await?;
        let mut out = Vec::new();
        for mr in list(&merges) {
            out.push(self.pull(repo, mr).await?);
        }
        Ok(out)
    }

    pub(super) async fn review_pull_request(
        &self,
        repo: &str,
        number: i64,
        body: &str,
    ) -> Result<Comment> {
        let path = format!("{}/notes", Self::mr_path(repo, number));
        let note: Value = self
            .http
            .json(Call::post(&path, json!({ "body": body })))
            .await?;
        Ok(comment(&note))
    }

    pub(super) async fn retarget_pull_request(
        &self,
        repo: &str,
        number: i64,
        base: &str,
    ) -> Result<()> {
        let call = Call::put(
            &Self::mr_path(repo, number),
            json!({ "target_branch": base }),
        )
        .idempotent();
        self.http.json::<Value>(call).await?;
        Ok(())
    }

    pub(super) async fn close_merge_request(&self, repo: &str, number: i64) -> Result<()> {
        let call = Call::put(
            &Self::mr_path(repo, number),
            json!({ "state_event": "close" }),
        )
        .idempotent();
        self.http.json::<Value>(call).await?;
        Ok(())
    }

    pub(super) async fn mark_pull_request_ready(&self, repo: &str, number: i64) -> Result<()> {
        let path = Self::mr_path(repo, number);
        let mr = self.get(&path).await?;
        let title = text(&mr["title"]);
        let ready = without_draft_marker(title);
        if ready != title {
            let call = Call::put(&path, json!({ "title": ready })).idempotent();
            self.http.json::<Value>(call).await?;
        }
        Ok(())
    }

    pub(super) async fn list_checks(&self, repo: &str, sha: &str) -> Result<Vec<Check>> {
        let project = Self::project(repo);
        let pipelines = self
            .get(&format!("{project}/pipelines?sha={}&per_page=1", enc(sha)))
            .await?;
        let Some(latest) = list(&pipelines).first() else {
            return Ok(Vec::new());
        };
        let pipeline = format!("{project}/pipelines/{}", id_text(&latest["id"]));
        let jobs = self.pages(&format!("{pipeline}/jobs?per_page=100")).await?;
        let bridges = self
            .pages(&format!("{pipeline}/bridges?per_page=100"))
            .await?;
        let mut checks: Vec<Check> = jobs.iter().chain(&bridges).map(check).collect();
        let synthetic = |status: &str, conclusion: Option<&str>| Check {
            name: "pipeline".to_owned(),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
            ..Check::default()
        };
        let concluded = |conclusion: &str| {
            checks
                .iter()
                .any(|c| c.conclusion.as_deref() == Some(conclusion))
        };
        let status = text(&latest["status"]);
        let extra = if status == "failed" && !concluded("failure") {
            Some(synthetic("completed", Some("failure")))
        } else if status == "canceled" && !concluded("cancelled") {
            Some(synthetic("completed", Some("cancelled")))
        } else if checks.is_empty() && PIPELINE_PENDING.contains(&status) {
            Some(synthetic("in_progress", None))
        } else {
            None
        };
        checks.extend(extra);
        Ok(checks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_markers_are_stripped_case_insensitively() {
        for (title, ready) in [
            ("Draft: feat x", "feat x"),
            ("  [DRAFT]   feat x", "feat x"),
            ("(draft)feat x", "feat x"),
            ("feat x", "feat x"),
            ("feat: draft: x", "feat: draft: x"),
            ("Drafts are fun", "Drafts are fun"),
        ] {
            assert_eq!(without_draft_marker(title), ready, "{title}");
        }
    }
}
