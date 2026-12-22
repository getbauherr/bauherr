use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::Json;

use super::catalog::{
    Catalog, Converted, ListedModel, PriceChange, convert_catalog, price_changes, refusal,
};
use super::instance_state::{get_state, set_state};
use super::llm::tier_models;
use super::{Gateway, GatewayError, iso};

pub const BASE_FILE: &str = "base-costs.json";
const SHIPPED_FILE: &str = "anthropic.json";
const SHIPPED_IN_REPO: &str = "deploy/gateway/catalogs/anthropic.json";
const MAX_BYTES: usize = 5_000_000;
const REFRESH_EVERY: TimeDelta = TimeDelta::hours(24);
const RETRY_EVERY: TimeDelta = TimeDelta::hours(1);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceError {
    pub at: String,
    pub message: String,
}

/// The state of the price catalog, stored under `instance_state` key `prices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceStatus {
    /// Empty before the first successful refresh.
    pub fetched_at: String,
    pub attempted_at: String,
    /// Host the catalog came from.
    pub source: String,
    pub generated_at: Option<String>,
    pub models: usize,
    pub error: Option<PriceError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Vec<PriceChange>>,
    pub version: u32,
}

/// How a refresh was asked for.
#[derive(Debug, Clone, Copy)]
pub struct Refresh {
    /// Skip the freshness check ("Update now").
    pub force: bool,
    pub now: DateTime<Utc>,
}

fn is_fresh(before: &PriceStatus, now: DateTime<Utc>) -> bool {
    let (stamp, within) = match before.error {
        None => (&before.fetched_at, REFRESH_EVERY),
        Some(_) => (&before.attempted_at, RETRY_EVERY),
    };
    DateTime::parse_from_rfc3339(stamp).is_ok_and(|at| now - at.to_utc() < within)
}

/// `claude-opus-5-5` for `ws-acme/anthropic/claude-opus-5-5[1m]`.
fn model_name(model: &str) -> String {
    let trimmed = match (model.find('['), model.ends_with(']')) {
        (Some(open), true) => &model[..open],
        _ => model,
    };
    match trimmed.rsplit('/').next() {
        Some(last) if !last.is_empty() => last.to_owned(),
        _ => "unknown".to_owned(),
    }
}

pub async fn load_price_status(pool: &PgPool) -> Result<Option<PriceStatus>, sqlx::Error> {
    get_state(pool, "prices").await
}

pub async fn load_model_list(pool: &PgPool) -> Result<Vec<ListedModel>, sqlx::Error> {
    Ok(get_state(pool, "price-models").await?.unwrap_or_default())
}

async fn read_catalog(path: &Path) -> Option<Catalog> {
    serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()
}

impl Gateway {
    fn catalog_dir(&self) -> PathBuf {
        self.config_dir().join("catalogs")
    }

    async fn previous_catalog(&self) -> Option<Catalog> {
        let dir = self.catalog_dir();
        match read_catalog(&dir.join(BASE_FILE)).await {
            Some(found) => Some(found),
            None => match read_catalog(&dir.join(SHIPPED_FILE)).await {
                Some(found) => Some(found),
                None => read_catalog(Path::new(SHIPPED_IN_REPO)).await,
            },
        }
    }

    /// Model names the live Workspaces map their tiers to.
    async fn models_in_use(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
        let rows: Vec<(i64, Json<serde_json::Value>)> = sqlx::query_as(
            "SELECT id, model_by_tier FROM workspaces WHERE archived_at IS NULL ORDER BY id",
        )
        .fetch_all(pool)
        .await?;
        let mut used: Vec<String> = Vec::new();
        for (id, Json(stored)) in rows {
            let names: Vec<String> = match tier_models(pool, id).await {
                Ok(models) => [models.cheap, models.standard, models.strong]
                    .iter()
                    .map(|m| model_name(m))
                    .collect(),
                Err(_) => stored
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(_, model)| model.as_str().map(model_name))
                    .collect(),
            };
            for name in names {
                if !used.contains(&name) {
                    used.push(name);
                }
            }
        }
        Ok(used)
    }

    async fn download(&self, source: &str) -> Result<Vec<u8>, String> {
        let client = reqwest::Client::builder()
            .redirect(Policy::custom(|attempt| {
                attempt.error("redirects are refused")
            }))
            .build()
            .map_err(|_| format!("{source} could not be reached"))?;
        let mut answer = client
            .get(&self.config.prices_url)
            .header("accept", "application/json")
            .timeout(DOWNLOAD_TIMEOUT)
            .send()
            .await
            .map_err(|_| format!("{source} could not be reached"))?;
        if !answer.status().is_success() {
            return Err(format!(
                "{source} answered HTTP {}",
                answer.status().as_u16()
            ));
        }
        let too_large = format!("the catalog is larger than {} MB", MAX_BYTES / 1_000_000);
        if answer
            .content_length()
            .is_some_and(|len| len > MAX_BYTES as u64)
        {
            return Err(too_large);
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer
            .chunk()
            .await
            .map_err(|_| format!("{source} could not be reached"))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BYTES {
                return Err(too_large);
            }
        }
        Ok(body)
    }

    async fn fetch_catalog(&self, source: &str) -> Result<Converted, String> {
        let body = self.download(source).await?;
        let raw: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| "the answer is not JSON".to_owned())?;
        convert_catalog(&raw)
    }

    async fn store_catalog(&self, catalog: &Catalog) -> Result<(), GatewayError> {
        let dir = self.catalog_dir();
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(BASE_FILE);
        let tmp = dir.join(format!("{BASE_FILE}.tmp"));
        match tokio::fs::remove_file(&tmp).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        tokio::fs::write(
            &tmp,
            serde_json::to_vec(catalog).map_err(|e| GatewayError::Config(e.to_string()))?,
        )
        .await?;
        tokio::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .await?;
        tokio::fs::rename(tmp, path).await?;
        Ok(())
    }

    async fn record_failure(
        pool: &PgPool,
        before: Option<PriceStatus>,
        source: &str,
        stamp: &str,
        message: String,
    ) -> Result<PriceStatus, GatewayError> {
        let status = PriceStatus {
            fetched_at: before
                .as_ref()
                .map(|b| b.fetched_at.clone())
                .unwrap_or_default(),
            attempted_at: stamp.to_owned(),
            source: source.to_owned(),
            generated_at: before.as_ref().and_then(|b| b.generated_at.clone()),
            models: before.as_ref().map_or(0, |b| b.models),
            error: Some(PriceError {
                at: stamp.to_owned(),
                message: message.clone(),
            }),
            changed: before.and_then(|b| b.changed),
            version: 1,
        };
        set_state(pool, "prices", &status).await?;
        tracing::warn!(source, message, "price refresh failed");
        Ok(status)
    }

    /// Downloads the price catalog and, when it passes the guards, makes it the one the gateway prices
    /// with. A refusal or failure is recorded in the returned status and leaves the previous catalog.
    /// Skipped while the stored status is fresh (a day, an hour after a failure) unless `force`; returns
    /// the stored status when refreshing is switched off.
    pub async fn refresh_prices(
        &self,
        pool: &PgPool,
        o: Refresh,
    ) -> Result<Option<PriceStatus>, GatewayError> {
        let before = load_price_status(pool).await?;
        if !self.config.prices_refresh() {
            return Ok(before);
        }
        if !o.force
            && before
                .as_ref()
                .is_some_and(|status| is_fresh(status, o.now))
        {
            return Ok(before);
        }
        let source = reqwest::Url::parse(&self.config.prices_url)
            .ok()
            .and_then(|url| {
                url.host_str().map(|host| {
                    host.to_owned() + &url.port().map_or(String::new(), |p| format!(":{p}"))
                })
            })
            .unwrap_or_else(|| self.config.prices_url.clone());
        let stamp = iso(o.now);
        let converted = match self.fetch_catalog(&source).await {
            Ok(converted) => converted,
            Err(message) => {
                return Self::record_failure(pool, before, &source, &stamp, message)
                    .await
                    .map(Some);
            }
        };
        let prev = self.previous_catalog().await;
        if let Some(why) = refusal(prev.as_ref(), &converted.catalog) {
            return Self::record_failure(pool, before, &source, &stamp, why)
                .await
                .map(Some);
        }
        self.store_catalog(&converted.catalog).await?;
        if let Err(error) = self.sync_managed_config().await {
            tracing::warn!(%error, "listing the price catalog in the gateway config failed");
        }
        let used = Self::models_in_use(pool).await.unwrap_or_default();
        let status = PriceStatus {
            fetched_at: stamp.clone(),
            attempted_at: stamp,
            source: source.clone(),
            generated_at: Some(converted.catalog.metadata.generated_at.clone()),
            models: converted.list.len(),
            error: None,
            changed: Some(price_changes(prev.as_ref(), &converted.catalog, &used)),
            version: 1,
        };
        set_state(pool, "price-models", &converted.list).await?;
        set_state(pool, "prices", &status).await?;
        tracing::info!(models = status.models, source, "price refresh");
        Ok(Some(status))
    }
}
