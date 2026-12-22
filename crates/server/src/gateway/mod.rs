//! The agentgateway: its admin API, `config.yaml`, provider presets, request log, price catalog, cost
//! measurement, and the model client the rest of the server calls.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::GatewayConfig;
use crate::secrets::SecretError;
use crate::state::Tier;

pub mod admin;
pub mod catalog;
pub mod cost_store;
pub mod files;
pub mod health;
pub mod instance_state;
pub mod llm;
pub mod managed;
pub mod prices;
pub mod providers;
pub mod usage;
mod yaml;

pub use admin::{BudgetStatus, KeyWorkspace};
pub use llm::{GatewayLlm, TierModels};

/// `bytes` random bytes as lowercase hex.
pub(crate) fn random_hex(bytes: usize) -> Result<String, GatewayError> {
    use std::fmt::Write;
    let mut raw = vec![0_u8; bytes];
    getrandom::fill(&mut raw).map_err(|error| GatewayError::Config(error.to_string()))?;
    Ok(raw.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// A time the way JavaScript wrote it into the stored documents: `2026-11-19T10:00:00.000Z`.
pub(crate) fn iso(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[must_use]
pub fn default_model(tier: Tier) -> &'static str {
    match tier {
        Tier::Cheap => "claude-haiku-5-5",
        Tier::Standard => "claude-sonnet-5-5",
        Tier::Strong => "claude-opus-5-5",
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    /// The admin API failed: `gateway <METHOD> <path>: <status|network error>`.
    #[error("{0}")]
    Admin(String),
    #[error("workspace {0} has no gateway key")]
    NoKey(String),
    #[error("gateway management is off: GATEWAY_ADMIN_URL is not set")]
    Off,
    #[error("the request log is off: GATEWAY_DATABASE_URL is not set")]
    NoRequestLog,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Render(#[from] providers::RenderError),
    #[error("unknown provider preset {0:?}")]
    UnknownPreset(String),
    #[error("{0}")]
    Config(String),
}

/// Handle on the gateway of this installation. Cheap to share behind an `Arc`.
pub struct Gateway {
    pub(crate) config: GatewayConfig,
    pub(crate) http: reqwest::Client,
    /// Wait before the second admin call attempt; doubles for each further one.
    pub retry_base: Duration,
    budget_cache: Mutex<HashMap<String, (Instant, BudgetStatus)>>,
}

impl Gateway {
    #[must_use]
    pub fn new(config: &GatewayConfig) -> Self {
        Self {
            config: config.clone(),
            http: reqwest::Client::new(),
            retry_base: Duration::from_millis(250),
            budget_cache: Mutex::default(),
        }
    }

    /// Whether the admin API is configured; without it nothing is written to the gateway.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.config.admin_url.is_some()
    }

    /// Whether the gateway's request log is configured.
    #[must_use]
    pub fn has_request_log(&self) -> bool {
        self.config.database_url.is_some()
    }

    pub(crate) fn config_dir(&self) -> PathBuf {
        self.config.config_dir.clone()
    }
}
