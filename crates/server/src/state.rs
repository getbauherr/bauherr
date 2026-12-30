use std::sync::Arc;

use async_trait::async_trait;
use bauherr_forge::{Forge, ForgeError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::alerts::AlertLimits;
use crate::clock::{Clock, SystemClock};
use crate::config::{Config, Keys};
use crate::engine::{Engine, Wired};
use crate::error::ApiError;
use crate::forge_io::connect::Connector;
use crate::forge_io::writer::{ForgeWriter, MirrorStore, writer_for};
use crate::gateway::{Gateway, GatewayLlm};
use crate::mirror::OwnWrites;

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
    /// Builds the forge clients of the process; the Runner asks it for the git password of a Connection.
    pub connector: Arc<Connector>,
    /// The forge writer of the process, over `forges` and the Mirror.
    pub writer: ForgeWriter,
    /// The one engine of the process: it writes to the forges of `forges` and merges through `merge`.
    pub engine: Engine,
    /// How many alerts each Product sent in the running minute.
    pub alert_limits: Arc<AlertLimits>,
    /// When this process started.
    pub started_at: DateTime<Utc>,
}

/// What a process or a test puts behind the seams of a state.
pub struct Seams {
    pub clock: Arc<dyn Clock>,
    pub forges: Arc<dyn Forges>,
    pub connector: Arc<Connector>,
    pub llm: Arc<dyn Llm>,
    /// `None` merges through the forge writer, as a running server does.
    pub merge: Option<Arc<dyn Merge>>,
}

#[cfg(feature = "fake-forge")]
impl Seams {
    /// The shared fake forge and the scripted models, as `BAUHERR_E2E_FAKE_FORGE` asks for.
    fn faked(self, pool: &PgPool, keys: &Arc<Keys>) -> Self {
        let forges =
            Connector::new(pool.clone(), keys.clone()).with_fake(crate::seed::fake::shared());
        Self {
            forges: Arc::new(forges),
            llm: Arc::new(crate::seed::FakeLlm::default()),
            ..self
        }
    }
}

impl AppState {
    /// The state of a running process: the system clock, the forge of each Connection, the models behind
    /// the gateway.
    pub fn live(config: Config, pool: PgPool) -> anyhow::Result<Self> {
        let keys = Arc::new(config.keys()?);
        if pool.options().get_max_connections() < 2 {
            anyhow::bail!(
                "DATABASE_POOL_MAX is 1, but a Ticket advances on two connections: set it to 2 or more"
            );
        }
        let connector = Arc::new(Connector::new(pool.clone(), keys.clone()));
        let seams = Seams {
            clock: Arc::new(SystemClock),
            forges: connector.clone(),
            connector,
            llm: Arc::new(GatewayLlm::new(pool.clone(), keys.clone(), &config.gateway)),
            merge: None,
        };
        #[cfg(feature = "fake-forge")]
        let seams = if config.e2e_fake_forge {
            seams.faked(&pool, &keys)
        } else {
            seams
        };
        Ok(Self::with(config, keys, pool, seams))
    }

    /// The state over `seams`, with its forge writer, its Mirror and its engine.
    pub fn with(config: Config, keys: Arc<Keys>, pool: PgPool, seams: Seams) -> Self {
        let Seams {
            clock,
            forges,
            connector,
            llm,
            merge,
        } = seams;
        let mirror: Arc<dyn MirrorStore> = Arc::new(OwnWrites::new(pool.clone()));
        let writer = writer_for(pool.clone(), forges.clone(), clock.clone(), mirror.clone());
        let merge = merge.unwrap_or_else(|| Arc::new(writer.clone()));
        let engine = Engine::over(
            pool.clone(),
            clock.clone(),
            forges.clone(),
            merge.clone(),
            Some(mirror),
            Arc::new(Wired),
        );
        Self {
            gateway: Arc::new(Gateway::new(&config.gateway)),
            started_at: clock.now(),
            config: Arc::new(config),
            pool,
            keys,
            clock,
            forges,
            llm,
            merge,
            connector,
            writer,
            engine,
            alert_limits: Arc::default(),
        }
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
