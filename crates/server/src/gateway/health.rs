use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use super::instance_state::set_state;
use super::{Gateway, GatewayError, iso};

/// The newest request log migration of the gateway this image knows.
pub const KNOWN_REQUEST_LOG_MIGRATION: i64 = 3;
const READY_PORT: u16 = 15021;
const READY_TIMEOUT: Duration = Duration::from_secs(3);
const STATE_KEY: &str = "gateway";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayHealth {
    pub checked_at: String,
    pub up: bool,
    pub message: Option<String>,
    pub migration: Option<i64>,
}

/// What to tell the operator when the gateway does not answer; `None` while it is up.
#[must_use]
pub fn down_message(up: bool, migration: Option<i64>) -> Option<String> {
    if up {
        return None;
    }
    Some(match migration {
        Some(found) if found > KNOWN_REQUEST_LOG_MIGRATION => format!(
            "The gateway is not running and its database is newer (migration {found}) \
             than this image knows ({KNOWN_REQUEST_LOG_MIGRATION}). \
             Never downgrade the gateway image: start the version you ran before, or a newer one."
        ),
        _ => "The gateway does not answer. Check `docker compose logs gateway`.".to_owned(),
    })
}

/// The readiness probe of a gateway URL: its host on port 15021, path `/healthz/ready`.
#[must_use]
pub fn ready_url(gateway_url: &str) -> Option<Url> {
    let mut url = Url::parse(gateway_url).ok()?.join("/healthz/ready").ok()?;
    url.set_port(Some(READY_PORT)).ok()?;
    Some(url)
}

impl Gateway {
    async fn request_log_migration(&self) -> Option<i64> {
        let mut log = self.connect_request_log().await.ok()?;
        let newest: Option<i64> = sqlx::query_scalar(
            "SELECT max(version)::bigint FROM _agentgateway_request_log_migrations",
        )
        .fetch_one(&mut log)
        .await
        .ok()?;
        newest.filter(|version| *version != 0)
    }

    /// Probes the gateway (readiness on port 15021, request log migration) and stores the result under
    /// `instance_state` key `gateway`.
    pub async fn check(
        &self,
        pool: &PgPool,
        now: DateTime<Utc>,
    ) -> Result<GatewayHealth, GatewayError> {
        let migration = self.request_log_migration().await;
        let up = match self.config.url.as_deref().and_then(ready_url) {
            Some(url) => self
                .http
                .get(url)
                .timeout(READY_TIMEOUT)
                .send()
                .await
                .is_ok_and(|answer| answer.status().is_success()),
            None => false,
        };
        let health = GatewayHealth {
            checked_at: iso(now),
            up,
            message: down_message(up, migration),
            migration,
        };
        set_state(pool, STATE_KEY, &health).await?;
        Ok(health)
    }
}
