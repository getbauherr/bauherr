use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::types::{Check, Deployment, DeploymentState, Release, Repository};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireRepo {
    #[serde(deserialize_with = "super::nn")]
    pub full_name: String,
    #[serde(deserialize_with = "super::nn")]
    pub default_branch: String,
    #[serde(deserialize_with = "super::nn")]
    pub html_url: String,
    #[serde(deserialize_with = "super::nn")]
    pub permissions: Permissions,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Permissions {
    #[serde(deserialize_with = "super::nn")]
    pub push: bool,
}

impl WireRepo {
    pub fn into_repository(self) -> Repository {
        Repository {
            full_name: self.full_name,
            default_branch: self.default_branch,
            url: self.html_url,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireCheckRun {
    #[serde(deserialize_with = "super::nn")]
    pub name: String,
    #[serde(deserialize_with = "super::nn")]
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    #[serde(deserialize_with = "super::nn")]
    pub html_url: String,
}

impl WireCheckRun {
    pub fn into_check(self) -> Check {
        Check {
            name: self.name,
            status: self.status,
            conclusion: self.conclusion,
            started_at: self.started_at,
            url: Some(self.html_url).filter(|u| !u.is_empty()),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireStatus {
    #[serde(deserialize_with = "super::nn")]
    pub context: String,
    #[serde(deserialize_with = "super::nn")]
    pub state: String,
    pub created_at: Option<DateTime<Utc>>,
}

impl WireStatus {
    pub fn into_check(self) -> Check {
        let pending = self.state == "pending";
        Check {
            name: self.context,
            status: if pending { "in_progress" } else { "completed" }.to_owned(),
            conclusion: (!pending).then(|| {
                if self.state == "success" {
                    "success"
                } else {
                    "failure"
                }
                .to_owned()
            }),
            started_at: self.created_at,
            url: None,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CombinedStatus {
    #[serde(deserialize_with = "super::nn")]
    pub statuses: Vec<WireStatus>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireRelease {
    #[serde(deserialize_with = "super::nn")]
    pub id: i64,
    #[serde(deserialize_with = "super::nn")]
    pub tag_name: String,
    pub body: Option<String>,
    #[serde(deserialize_with = "super::nn")]
    pub html_url: String,
    #[serde(deserialize_with = "super::nn")]
    pub draft: bool,
    pub created_at: Option<DateTime<Utc>>,
}

impl WireRelease {
    pub fn into_release(self, sha: String) -> Release {
        Release {
            id: self.id.to_string(),
            tag: self.tag_name,
            sha,
            body: self.body.unwrap_or_default(),
            url: self.html_url,
            created_at: self.created_at,
            draft: self.draft,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireDeployment {
    #[serde(deserialize_with = "super::nn")]
    pub id: i64,
    #[serde(deserialize_with = "super::nn")]
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct DeploymentStatus {
    #[serde(deserialize_with = "super::nn")]
    pub state: String,
    pub environment_url: Option<String>,
}

impl WireDeployment {
    pub fn into_deployment(self, latest: Option<DeploymentStatus>) -> Deployment {
        let latest = latest.unwrap_or_default();
        let state = match latest.state.as_str() {
            "success" => DeploymentState::Success,
            "failure" | "error" => DeploymentState::Failure,
            _ => DeploymentState::Pending,
        };
        Deployment {
            sha: self.sha,
            url: latest.environment_url,
            state,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireCommit {
    #[serde(deserialize_with = "super::nn")]
    pub sha: String,
    #[serde(deserialize_with = "super::nn")]
    pub commit: CommitData,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CommitData {
    #[serde(deserialize_with = "super::nn")]
    pub tree: Sha,
    #[serde(deserialize_with = "super::nn")]
    pub committer: Committer,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Sha {
    #[serde(deserialize_with = "super::nn")]
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Committer {
    #[serde(deserialize_with = "super::nn")]
    pub date: DateTime<Utc>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireBranch {
    #[serde(deserialize_with = "super::nn")]
    pub commit: Sha,
    #[serde(deserialize_with = "super::nn")]
    pub protected: bool,
    #[serde(deserialize_with = "super::nn")]
    pub protection: Protection,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Protection {
    #[serde(deserialize_with = "super::nn")]
    pub required_status_checks: RequiredContexts,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RequiredContexts {
    #[serde(deserialize_with = "super::nn")]
    pub contexts: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Rule {
    #[serde(rename = "type")]
    #[serde(deserialize_with = "super::nn")]
    pub kind: String,
    #[serde(deserialize_with = "super::nn")]
    pub parameters: RuleParameters,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RuleParameters {
    #[serde(deserialize_with = "super::nn")]
    pub required_status_checks: Vec<RuleContext>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RuleContext {
    #[serde(deserialize_with = "super::nn")]
    pub context: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tree {
    #[serde(deserialize_with = "super::nn")]
    pub tree: Vec<TreeEntry>,
    #[serde(deserialize_with = "super::nn")]
    pub truncated: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct TreeEntry {
    #[serde(rename = "type")]
    #[serde(deserialize_with = "super::nn")]
    pub kind: String,
    #[serde(deserialize_with = "super::nn")]
    pub path: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireFile {
    #[serde(deserialize_with = "super::nn")]
    pub encoding: String,
    #[serde(deserialize_with = "super::nn")]
    pub content: String,
    #[serde(deserialize_with = "super::nn")]
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Named {
    #[serde(deserialize_with = "super::nn")]
    pub name: String,
    #[serde(rename = "type")]
    #[serde(deserialize_with = "super::nn")]
    pub kind: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RefObject {
    #[serde(deserialize_with = "super::nn")]
    pub object: Sha,
}
