//! What a webhook delivery says changed: items to read again, or a commit whose pull requests to read again.
//! A body of another shape says nothing.

use bauherr_core::intake::ItemKind;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookItem {
    pub repo: String,
    pub kind: ItemKind,
    pub number: i64,
}

/// A commit that got a status or a deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookHead {
    pub repo: String,
    pub sha: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reduced {
    pub items: Vec<HookItem>,
    pub heads: Vec<HookHead>,
}

fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, key| value.get(key))
}

fn text<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    at(value, path)?.as_str().filter(|text| !text.is_empty())
}

fn number(value: &Value, path: &[&str]) -> Option<i64> {
    at(value, path)?.as_i64().filter(|number| *number > 0)
}

fn items(repo: &str, kind: ItemKind, numbers: impl IntoIterator<Item = i64>) -> Reduced {
    let item = |number| HookItem {
        repo: repo.to_owned(),
        kind,
        number,
    };
    Reduced {
        items: numbers.into_iter().map(item).collect(),
        heads: Vec::new(),
    }
}

fn head(repo: &str, sha: &str) -> Reduced {
    Reduced {
        items: Vec::new(),
        heads: vec![HookHead {
            repo: repo.to_owned(),
            sha: sha.to_owned(),
        }],
    }
}

fn pulls(holder: &Value) -> Option<Vec<i64>> {
    let pulls = holder.get("pull_requests")?.as_array()?;
    pulls.iter().map(|pull| number(pull, &["number"])).collect()
}

fn github(event: &str, body: &Value) -> Option<Reduced> {
    let repo = || text(body, &["repository", "full_name"]);
    Some(match event {
        "issues" | "issue_comment" => {
            let kind = match at(body, &["issue", "pull_request"]) {
                Some(_) => ItemKind::Pr,
                None => ItemKind::Issue,
            };
            items(repo()?, kind, [number(body, &["issue", "number"])?])
        }
        "pull_request" | "pull_request_review" => {
            let pull = number(body, &["pull_request", "number"])?;
            items(repo()?, ItemKind::Pr, [pull])
        }
        "check_run" | "check_suite" => items(repo()?, ItemKind::Pr, pulls(body.get(event)?)?),
        "deployment_status" => head(repo()?, text(body, &["deployment", "sha"])?),
        "status" => head(repo()?, text(body, &["sha"])?),
        _ => return None,
    })
}

/// The items and commits a GitHub delivery of `event` (header `X-GitHub-Event`) names.
pub fn reduce_github(event: &str, body: &Value) -> Reduced {
    github(event, body).unwrap_or_default()
}

/// Whether the optional object under `key` is left out or carries a valid `iid`.
fn iid_fits(body: &Value, key: &str, null_counts_as_absent: bool) -> bool {
    match body.get(key) {
        None => true,
        Some(Value::Null) => null_counts_as_absent,
        Some(value) => number(value, &["iid"]).is_some(),
    }
}

fn commit_sha(url: &str) -> Option<&str> {
    let (before, sha) = url.rsplit_once('/')?;
    let hex = sha
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    (before.ends_with("/commit") && hex && (7..=64).contains(&sha.len())).then_some(sha)
}

fn gitlab(event: &str, body: &Value) -> Option<Reduced> {
    let repo = text(body, &["project", "path_with_namespace"])?;
    Some(match event {
        "Issue Hook" | "Merge Request Hook" => {
            let kind = if event == "Issue Hook" {
                ItemKind::Issue
            } else {
                ItemKind::Pr
            };
            items(repo, kind, [number(body, &["object_attributes", "iid"])?])
        }
        "Note Hook" => {
            let noteable = at(body, &["object_attributes", "noteable_type"])?.as_str()?;
            if !iid_fits(body, "issue", false) || !iid_fits(body, "merge_request", false) {
                return None;
            }
            match noteable {
                "Issue" => items(repo, ItemKind::Issue, [number(body, &["issue", "iid"])?]),
                "MergeRequest" => {
                    let pull = number(body, &["merge_request", "iid"])?;
                    items(repo, ItemKind::Pr, [pull])
                }
                _ => return None,
            }
        }
        "Pipeline Hook" => {
            let sha = text(body, &["object_attributes", "sha"])?;
            if !iid_fits(body, "merge_request", true) {
                return None;
            }
            match number(body, &["merge_request", "iid"]) {
                Some(pull) => items(repo, ItemKind::Pr, [pull]),
                None => head(repo, sha),
            }
        }
        "Deployment Hook" => head(repo, commit_sha(body.get("commit_url")?.as_str()?)?),
        _ => return None,
    })
}

/// The items and commits a GitLab delivery of `event` (header `X-Gitlab-Event`) names.
pub fn reduce_gitlab(event: &str, body: &Value) -> Reduced {
    gitlab(event, body).unwrap_or_default()
}
