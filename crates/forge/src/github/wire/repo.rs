use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::types::{Check, Deployment, DeploymentState, Release, Repository};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireRepo {
    pub full_name: String,
    pub default_branch: String,
    pub html_url: String,
    pub permissions: Permissions,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Permissions {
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
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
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
    pub context: String,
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
    pub statuses: Vec<WireStatus>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireRelease {
    pub id: i64,
    pub tag_name: String,
    pub body: Option<String>,
    pub html_url: String,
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
    pub id: i64,
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct DeploymentStatus {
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
    pub sha: String,
    pub commit: CommitData,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct CommitData {
    pub tree: Sha,
    pub committer: Committer,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Sha {
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Committer {
    pub date: DateTime<Utc>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireBranch {
    pub commit: Sha,
    pub protected: bool,
    pub protection: Protection,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Protection {
    pub required_status_checks: RequiredContexts,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RequiredContexts {
    pub contexts: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub parameters: RuleParameters,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RuleParameters {
    pub required_status_checks: Vec<RuleContext>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RuleContext {
    pub context: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tree {
    pub tree: Vec<TreeEntry>,
    pub truncated: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct TreeEntry {
    #[serde(rename = "type")]
    pub kind: String,
    pub path: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct WireFile {
    pub encoding: String,
    pub content: String,
    pub sha: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Named {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RefObject {
    pub object: Sha,
}
