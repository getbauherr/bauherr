use std::sync::Arc;

use async_trait::async_trait;
use bauherr_forge::{Forge, ForgeError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::clock::{Clock, SystemClock};
use crate::config::{Config, Keys};
use crate::error::ApiError;
use crate::forge_io::connect::Connector;
use crate::gateway::{Gateway, GatewayLlm};

/// What every handler and job gets. The trait objects are the seams tests replace.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub keys: Arc<Keys>,
    pub clock: Arc<dyn Clock>,
    pub forges: Arc<dyn Forges>,
    pub llm: Arc<dyn Llm>,
    pub merge: Arc<dyn Merge>,
    pub gateway: Arc<Gateway>,
    /// When this process started.
    pub started_at: DateTime<Utc>,
}

impl AppState {
    /// The state of a running process: the system clock, the forge of each Connection, the models behind
    /// the gateway.
    pub fn live(config: Config, pool: PgPool) -> anyhow::Result<Self> {
        #[cfg(feature = "fake-forge")]
        if config.e2e_fake_forge {
            anyhow::bail!(
                "BAUHERR_E2E_FAKE_FORGE is set, but the fake forge is not wired into this build"
            );
        }
        let keys = Arc::new(config.keys()?);
        let clock = SystemClock;
        Ok(Self {
            forges: Arc::new(Connector::new(pool.clone(), keys.clone())),
            llm: Arc::new(GatewayLlm::new(pool.clone(), keys.clone(), &config.gateway)),
            merge: Arc::new(MergeNotWired),
            gateway: Arc::new(Gateway::new(&config.gateway)),
            started_at: clock.now(),
            clock: Arc::new(clock),
            pool,
            keys,
            config: Arc::new(config),
        })
    }
}

#[async_trait]
pub trait Forges: Send + Sync {
    /// The client of one forge Connection; `NotFound` when there is no such forge Connection.
    async fn forge(&self, connection_id: i64) -> Result<Arc<dyn Forge>, ApiError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Cheap,
    Standard,
    Strong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LlmError {
    /// No gateway or no gateway key: nothing to retry until a model provider is connected.
    #[error("{0}")]
    ModelNotConnected(String),
    /// The model did not answer.
    #[error("{0}")]
    ModelUnavailable(String),
}

#[async_trait]
pub trait Llm: Send + Sync {
    /// The answer text of the model the Workspace maps `tier` to. Callers ask for JSON in `system` and parse
    /// it themselves.
    async fn complete(
        &self,
        workspace_id: i64,
        tier: Tier,
        system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeTarget {
    pub record_id: i64,
    pub repo: String,
    pub pr: i64,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MergeError {
    #[error(transparent)]
    Forge(#[from] ForgeError),
    /// The merge could not be tried, for example the pull request is not in the Mirror yet.
    #[error("{0}")]
    NotReady(String),
}

#[async_trait]
pub trait Merge: Send + Sync {
    /// Merges the pull request while its head is still `head_sha`; returns the merge commit.
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError>;
}

struct MergeNotWired;

#[async_trait]
impl Merge for MergeNotWired {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        Err(MergeError::NotReady(format!(
            "Pull request {}#{} cannot be merged: this build has no forge writer.",
            target.repo, target.pr
        )))
    }
}
