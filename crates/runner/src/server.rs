use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Result<T> = std::result::Result<T, RunnerError>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunnerError {
    /// The run is no longer claimed with this lease: stop and write nothing.
    #[error("{0}")]
    LeaseLost(String),
    /// The forge is down or rate limited: give the run back with `release`.
    #[error("{0}")]
    Held(String),
    #[error("{0}")]
    Server(String),
}

impl From<std::io::Error> for RunnerError {
    fn from(error: std::io::Error) -> Self {
        Self::Server(error.to_string())
    }
}

/// A claimed run and the secret that proves the claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub run_id: i64,
    pub token: String,
}

/// Everything one run needs, fixed when it is claimed.
#[derive(Debug, Clone)]
pub struct Work {
    pub lease: Lease,
    pub record_id: i64,
    pub stage: String,
    pub role: String,
    /// The agent may write below `.bauherr/` only.
    pub read_only: bool,
    pub model: String,
    /// Gateway key of the Workspace. The proxy injects it; it is written to no file.
    pub gateway_key: String,
    pub checkout: Checkout,
    /// Files put into `.bauherr/` before the first turn, name to content.
    pub files: BTreeMap<String, String>,
    /// Ids of the record's criteria; the proofs of a verify run may name only these.
    pub criteria: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// Clone address without credentials.
    pub remote: String,
    /// User name sent with the token from `git_token`.
    pub user: String,
    pub default_branch: String,
    /// Branch the run works on.
    pub branch: String,
    /// Ref to start from instead of the default branch: the head of the pull request under work.
    pub from: Option<String>,
    /// Commit message when the run pushes its change; `None` when nothing leaves the checkout.
    pub push: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beat {
    /// Shown on the ticket as the latest step.
    pub step: Option<String>,
    /// Spent since the last beat.
    pub cost_micro_usd: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProofKind {
    Output,
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub criterion: String,
    pub kind: ProofKind,
    pub sha: String,
    pub body: Option<String>,
    pub url: Option<String>,
    pub exit_code: Option<i32>,
}

/// The commit a run leaves behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub head_sha: String,
    pub patch_id: String,
    pub pushed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// `result` is the agent's `.bauherr/result.json`. The server opens the pull request of a pushed branch
    /// and adds the facts of `sealed` to the result.
    Result {
        result: Value,
        sealed: Option<Sealed>,
    },
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    /// The result does not fit: the agent gets one turn to correct it.
    Refused(Vec<Problem>),
    Failed,
}

/// What the Runner asks of the server. The server implements it over its database and forge writer.
#[async_trait]
pub trait Server: Send + Sync {
    /// Claims the next queued run of a Product that uses the Runner; `None` when nothing waits.
    async fn claim(&self) -> Result<Option<Work>>;
    /// Extends the lease.
    async fn heartbeat(&self, lease: &Lease, beat: Beat) -> Result<()>;
    /// A fresh credential for clone and push.
    async fn git_token(&self, lease: &Lease) -> Result<String>;
    /// Comments the agent has not seen; they count as delivered afterwards.
    async fn comments(&self, lease: &Lease) -> Result<Vec<Value>>;
    /// Stores proofs and returns their ids in the same order.
    async fn proofs(&self, lease: &Lease, proofs: Vec<Proof>) -> Result<Vec<i64>>;
    async fn submit(&self, lease: &Lease, outcome: Outcome) -> Result<Verdict>;
    /// Gives the run back to the queue.
    async fn release(&self, lease: &Lease) -> Result<()>;
}
