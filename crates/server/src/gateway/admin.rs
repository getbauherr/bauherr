use std::time::{Duration, Instant};

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Connection, FromRow, PgPool};

use super::files::write_private;
use super::{Gateway, GatewayError};
use crate::config::Keys;
use crate::secrets::{decrypt, encrypt};

const KEYS: &str = "/api/config/resources/llm.apiKey";
const ATTEMPTS: u32 = 4;
const BUDGET_CACHE: Duration = Duration::from_secs(60);
const DEFAULT_BUDGET_MICRO_USD: i64 = 50_000_000;
const DEFAULT_BUDGET_TOKENS: i64 = 20_000_000;

/// What the gateway key of a Workspace is made from.
#[derive(Debug, Clone, FromRow)]
pub struct KeyWorkspace {
    pub id: i64,
    pub slug: String,
    pub gateway_key: Option<String>,
    pub budget_unit: String,
    pub budget_micro_usd_30d: Option<i64>,
    pub budget_tokens_30d: Option<i64>,
}

impl KeyWorkspace {
    pub async fn load(pool: &PgPool, id: i64) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(
            "SELECT id, slug, gateway_key, budget_unit, budget_micro_usd_30d, budget_tokens_30d
             FROM workspaces WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetStatus {
    pub spent_usd: f64,
    pub limit_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct Resource {
    id: String,
    value: ResourceValue,
}

#[derive(Debug, Deserialize)]
struct ResourceValue {
    key: Option<String>,
    metadata: Option<Metadata>,
    budgets: Option<Vec<Budget>>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Budget {
    limit: Limit,
}

#[derive(Debug, Deserialize)]
struct Limit {
    amount: f64,
}

/// `sk-bauherr-` and 48 hex digits.
pub fn new_key() -> Result<String, GatewayError> {
    Ok(format!("sk-bauherr-{}", super::random_hex(24)?))
}

#[must_use]
pub fn key_name(slug: &str) -> String {
    format!("workspace-{slug}")
}

fn session_key_name(slug: &str) -> String {
    format!("{}-session", key_name(slug))
}

fn micro_usd_amount(micro: i64) -> Value {
    if micro % 1_000_000 == 0 {
        json!(micro / 1_000_000)
    } else {
        #[allow(clippy::cast_precision_loss)]
        let usd = micro as f64 / 1e6;
        json!(usd)
    }
}

fn budget(ws: &KeyWorkspace) -> Value {
    let tokens = ws.budget_unit == "tokens";
    let amount = if tokens {
        json!(ws.budget_tokens_30d.unwrap_or(DEFAULT_BUDGET_TOKENS))
    } else {
        micro_usd_amount(ws.budget_micro_usd_30d.unwrap_or(DEFAULT_BUDGET_MICRO_USD))
    };
    json!([{
        "name": "monthly",
        "limit": { "unit": if tokens { "Tokens" } else { "USD" }, "amount": amount },
        "window": { "rolling": "30d" },
        "onBudgetExceeded": "Block",
    }])
}

impl Gateway {
    fn admin_url(&self) -> Result<&str, GatewayError> {
        self.config
            .admin_url
            .as_deref()
            .map(|url| url.trim_end_matches('/'))
            .ok_or(GatewayError::Off)
    }

    /// One admin API call: up to four attempts, waiting `retry_base * 2^n` before attempt `n`, retrying
    /// network errors and 5xx answers and giving up at once on anything below 500.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, GatewayError> {
        let url = format!("{}{path}", self.admin_url()?);
        let timeout = Duration::from_millis(self.config.admin_timeout_ms);
        let mut last = String::new();
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(self.retry_base * 2_u32.pow(attempt)).await;
            }
            let mut request = self.http.request(method.clone(), &url).timeout(timeout);
            if let Some(body) = body {
                request = request.json(body);
            }
            match request.send().await {
                Ok(answer) if answer.status().is_success() => match answer.json().await {
                    Ok(json) => return Ok(json),
                    Err(_) => "network error".clone_into(&mut last),
                },
                Ok(answer) => {
                    last = answer.status().as_u16().to_string();
                    if answer.status().as_u16() < 500 {
                        break;
                    }
                }
                Err(_) => "network error".clone_into(&mut last),
            }
        }
        Err(GatewayError::Admin(format!(
            "gateway {method} {path}: {last}"
        )))
    }

    async fn key_named(&self, name: &str) -> Result<Option<Resource>, GatewayError> {
        let listed = self.call(Method::GET, KEYS, None).await?;
        let resources = listed.get("resources").cloned().ok_or_else(|| {
            GatewayError::Admin(format!("gateway GET {KEYS}: the answer lists no resources"))
        })?;
        let resources: Vec<Resource> = serde_json::from_value(resources)
            .map_err(|error| GatewayError::Admin(format!("gateway GET {KEYS}: {error}")))?;
        Ok(resources
            .into_iter()
            .find(|r| r.value.metadata.as_ref().and_then(|m| m.name.as_deref()) == Some(name)))
    }

    async fn upsert_key(
        &self,
        existing: Option<&Resource>,
        value: Value,
    ) -> Result<(), GatewayError> {
        match existing {
            Some(found) => {
                self.call(
                    Method::PUT,
                    &format!("{KEYS}/{}", found.id),
                    Some(&json!({ "value": value })),
                )
                .await?;
            }
            None => {
                self.call(
                    Method::PUT,
                    KEYS,
                    Some(&json!({ "resources": [{ "value": value }] })),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Creates or updates the key of a Workspace (and its owner session key) at the gateway.
    pub async fn ensure_key(&self, keys: &Keys, ws: &KeyWorkspace) -> Result<(), GatewayError> {
        let stored = ws
            .gateway_key
            .as_deref()
            .filter(|stored| !stored.is_empty())
            .ok_or_else(|| GatewayError::NoKey(ws.slug.clone()))?;
        let name = key_name(&ws.slug);
        let value = json!({
            "key": decrypt(keys, stored)?,
            "metadata": { "name": name, "user": name },
            "allowedModels": [format!("ws-{}/*", ws.slug)],
            "budgets": budget(ws),
        });
        let existing = self.key_named(&name).await?;
        self.upsert_key(existing.as_ref(), value).await?;
        self.ensure_session_key(&ws.slug, false).await?;
        Ok(())
    }

    /// The owner session key of a Workspace, created when missing; `rotate` replaces it. The key is also
    /// written to `BAUHERR_SESSION_KEY_FILE` when set.
    pub async fn ensure_session_key(
        &self,
        slug: &str,
        rotate: bool,
    ) -> Result<String, GatewayError> {
        let name = session_key_name(slug);
        let existing = self.key_named(&name).await?;
        let kept = existing
            .as_ref()
            .and_then(|found| found.value.key.clone())
            .filter(|key| !key.is_empty() && !rotate);
        let key = match kept {
            Some(key) => key,
            None => new_key()?,
        };
        let value = json!({
            "key": key,
            "metadata": { "name": name, "user": key_name(slug), "kind": "owner-session" },
            "allowedModels": ["sub/*", "claude-*", format!("ws-{slug}/*")],
            "budgets": [{
                "name": "monthly",
                "limit": { "unit": "USD", "amount": self.config.session_budget_usd },
                "window": { "rolling": "30d" },
                "onBudgetExceeded": "Audit",
            }],
        });
        self.upsert_key(existing.as_ref(), value).await?;
        if let Some(file) = &self.config.session_key_file {
            write_private(file, &key).await?;
        }
        Ok(key)
    }

    pub async fn rotate_session_key(
        &self,
        pool: &PgPool,
        workspace_id: i64,
    ) -> Result<String, GatewayError> {
        let ws = Self::workspace(pool, workspace_id).await?;
        self.ensure_session_key(&ws.slug, true).await
    }

    /// Gives the Workspace a new gateway key and updates the gateway.
    pub async fn rotate_key(
        &self,
        pool: &PgPool,
        keys: &Keys,
        workspace_id: i64,
    ) -> Result<(), GatewayError> {
        let sealed = encrypt(keys, &new_key()?)?;
        sqlx::query("UPDATE workspaces SET gateway_key = $1, updated_at = now() WHERE id = $2")
            .bind(sealed)
            .bind(workspace_id)
            .execute(pool)
            .await?;
        let ws = Self::workspace(pool, workspace_id).await?;
        self.ensure_key(keys, &ws).await
    }

    /// Removes the key and the session key of a Workspace from the gateway.
    pub async fn delete_key(&self, slug: &str) -> Result<(), GatewayError> {
        for name in [key_name(slug), session_key_name(slug)] {
            if let Some(found) = self.key_named(&name).await? {
                self.call(Method::DELETE, &format!("{KEYS}/{}", found.id), None)
                    .await?;
            }
        }
        Ok(())
    }

    async fn workspace(pool: &PgPool, id: i64) -> Result<KeyWorkspace, GatewayError> {
        KeyWorkspace::load(pool, id)
            .await?
            .ok_or_else(|| GatewayError::Config(format!("workspace {id} does not exist")))
    }

    /// Spend of the last 30 days against the limit of the Workspace key; cached for a minute.
    pub async fn budget_status(&self, slug: &str) -> Result<BudgetStatus, GatewayError> {
        if let Some((at, status)) = self
            .budget_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(slug)
            && at.elapsed() < BUDGET_CACHE
        {
            return Ok(*status);
        }
        let mut log = self.connect_request_log().await?;
        let spent: Result<f64, sqlx::Error> = sqlx::query_scalar(
            "SELECT COALESCE(SUM(cost), 0)::float8 FROM request_logs
             WHERE agentgateway_user = $1 AND completed_at > now() - interval '30 days'",
        )
        .bind(key_name(slug))
        .fetch_one(&mut log)
        .await;
        log.close().await?;
        let spent = spent?;
        let limit = self.key_named(&key_name(slug)).await?.and_then(|found| {
            found
                .value
                .budgets
                .and_then(|budgets| budgets.first().map(|b| b.limit.amount))
        });
        let status = BudgetStatus {
            spent_usd: spent,
            limit_usd: limit,
        };
        self.budget_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(slug.to_owned(), (Instant::now(), status));
        Ok(status)
    }
}
