use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use sqlx::types::Json;

use super::admin::KeyWorkspace;
use super::{Gateway, default_model};
use crate::config::{GatewayConfig, Keys};
use crate::secrets::decrypt;
use crate::state::{ChatTurn, Llm, LlmError, Tier};

const MAX_TOKENS: u32 = 4000;
const TIMEOUT: Duration = Duration::from_secs(120);
const VERIFY_ATTEMPTS: u32 = 3;
const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);

/// The gateway model names a Workspace maps its tiers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierModels {
    pub cheap: String,
    pub standard: String,
    pub strong: String,
}

impl TierModels {
    #[must_use]
    pub fn get(&self, tier: Tier) -> &str {
        match tier {
            Tier::Cheap => &self.cheap,
            Tier::Standard => &self.standard,
            Tier::Strong => &self.strong,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TierModelsError {
    /// A tier names no model and the Workspace has no LLM provider Connection to take the default from.
    #[error("{0}")]
    NoConnection(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// A tier with a set model becomes `ws-<slug>/<model>`; one without becomes `ws-<slug>/<connection>/<default>`
/// on the first LLM provider Connection.
pub fn resolve_tier_models(
    slug: &str,
    set: &BTreeMap<String, String>,
    first_connection: Option<&str>,
) -> Result<TierModels, TierModelsError> {
    let one = |tier: Tier, name: &str| match set.get(name).filter(|model| !model.is_empty()) {
        Some(model) => Ok(format!("ws-{slug}/{model}")),
        None => first_connection
            .map(|conn| format!("ws-{slug}/{conn}/{}", default_model(tier)))
            .ok_or_else(|| {
                TierModelsError::NoConnection(format!(
                    "Workspace {slug} has no LLM provider Connection for tier \"{name}\""
                ))
            }),
    };
    Ok(TierModels {
        cheap: one(Tier::Cheap, "cheap")?,
        standard: one(Tier::Standard, "standard")?,
        strong: one(Tier::Strong, "strong")?,
    })
}

/// The tier models of one Workspace, read from its row and its first LLM provider Connection.
pub async fn tier_models(pool: &PgPool, workspace_id: i64) -> Result<TierModels, TierModelsError> {
    let (slug, Json(stored)): (String, Json<serde_json::Value>) =
        sqlx::query_as("SELECT slug, model_by_tier FROM workspaces WHERE id = $1")
            .bind(workspace_id)
            .fetch_one(pool)
            .await?;
    let set = stored
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(tier, model)| Some((tier.clone(), model.as_str()?.to_owned())))
        .collect();
    let first: Option<String> = sqlx::query_scalar(
        "SELECT slug FROM connections WHERE workspace_id = $1 AND kind = 'llm-provider' ORDER BY id LIMIT 1",
    )
    .bind(workspace_id)
    .fetch_optional(pool)
    .await?
    .flatten();
    resolve_tier_models(&slug, &set, first.as_deref())
}

/// The model client of the server: Messages calls through the gateway with the key of the Workspace.
pub struct GatewayLlm {
    pool: PgPool,
    keys: Arc<Keys>,
    url: Option<String>,
    http: reqwest::Client,
}

impl GatewayLlm {
    #[must_use]
    pub fn new(pool: PgPool, keys: Arc<Keys>, config: &GatewayConfig) -> Self {
        Self {
            pool,
            keys,
            url: config.url.clone(),
            http: reqwest::Client::new(),
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    content: Option<Vec<Part>>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

fn unavailable() -> LlmError {
    LlmError::ModelUnavailable("The model did not answer. Try again.".to_owned())
}

#[async_trait]
impl Llm for GatewayLlm {
    async fn complete(
        &self,
        workspace_id: i64,
        tier: Tier,
        system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError> {
        let Some(url) = &self.url else {
            return Err(LlmError::ModelNotConnected(
                "The model gateway is not set up: connect a model provider first.".to_owned(),
            ));
        };
        let ws = KeyWorkspace::load(&self.pool, workspace_id)
            .await
            .map_err(|_| unavailable())?
            .ok_or_else(|| {
                LlmError::ModelUnavailable("This Workspace does not exist.".to_owned())
            })?;
        let stored = ws
            .gateway_key
            .as_deref()
            .filter(|key| !key.is_empty())
            .ok_or_else(|| {
                LlmError::ModelNotConnected("This Workspace has no gateway key yet.".to_owned())
            })?;
        let key = decrypt(&self.keys, stored).map_err(|_| {
            LlmError::ModelNotConnected(
                "The gateway key of this Workspace cannot be read.".to_owned(),
            )
        })?;
        let models = tier_models(&self.pool, workspace_id)
            .await
            .map_err(|error| match error {
                TierModelsError::NoConnection(sentence) => LlmError::ModelNotConnected(sentence),
                TierModelsError::Db(_) => unavailable(),
            })?;
        let answer = self
            .http
            .post(format!("{}/v1/messages", url.trim_end_matches('/')))
            .bearer_auth(key)
            .timeout(TIMEOUT)
            .json(&json!({
                "model": models.get(tier),
                "max_tokens": MAX_TOKENS,
                "system": system,
                "messages": turns,
            }))
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !answer.status().is_success() {
            return Err(LlmError::ModelUnavailable(format!(
                "The model did not answer (HTTP {}). Try again.",
                answer.status().as_u16()
            )));
        }
        let body: Answer = answer.json().await.map_err(|_| unavailable())?;
        Ok(body
            .content
            .into_iter()
            .flatten()
            .find(|part| part.kind == "text")
            .and_then(|part| part.text)
            .unwrap_or_default())
    }
}

impl Gateway {
    /// Sends one token to `ws-<slug>/<model>` to see whether the Connection works. Up to three attempts;
    /// the error is the last status (`HTTP 401`) or `network error`.
    pub async fn verify_provider(
        &self,
        slug: &str,
        key: &str,
        model: &str,
        now: DateTime<Utc>,
    ) -> Result<DateTime<Utc>, String> {
        let Some(url) = &self.config.url else {
            return Err("network error".to_owned());
        };
        let mut last = "network error".to_owned();
        for attempt in 0..VERIFY_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(self.retry_base * 2).await;
            }
            let sent = self
                .http
                .post(format!("{}/v1/messages", url.trim_end_matches('/')))
                .bearer_auth(key)
                .timeout(VERIFY_TIMEOUT)
                .json(&json!({
                    "model": format!("ws-{slug}/{model}"),
                    "max_tokens": 1,
                    "messages": [{ "role": "user", "content": "ok" }],
                }))
                .send()
                .await;
            match sent {
                Ok(answer) if answer.status().is_success() => return Ok(now),
                Ok(answer) => last = format!("HTTP {}", answer.status().as_u16()),
                Err(_) => {}
            }
        }
        Err(last)
    }
}
