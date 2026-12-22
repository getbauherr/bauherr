use std::time::Duration;

use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::http::Options;
use crate::types::{ForgeError, ForgeKind, Result};

pub const API_URL: &str = "https://api.github.com";
const REFRESH_MARGIN_SECS: i64 = 300;

/// How a connection proves itself to GitHub: a personal access token, or a GitHub App installation.
pub enum Auth {
    Pat(String),
    App(AppAuth),
}

impl Auth {
    #[must_use]
    pub fn pat(token: impl Into<String>) -> Self {
        Self::Pat(token.into())
    }

    /// `api_url` is the API root of the GitHub the app is installed on (`https://api.github.com` when `None`).
    pub fn app(
        app_id: &str,
        installation_id: &str,
        private_key_pem: &str,
        api_url: Option<&str>,
        options: &Options,
    ) -> Result<Self> {
        let key = EncodingKey::from_rsa_pem(private_key_pem.as_bytes()).map_err(|e| {
            ForgeError::Unexpected {
                message: format!("GitHub App private key: {e}"),
            }
        })?;
        Ok(Self::App(AppAuth {
            app_id: app_id.to_owned(),
            token_url: format!(
                "{}/app/installations/{installation_id}/access_tokens",
                api_url.unwrap_or(API_URL)
            ),
            key,
            client: reqwest::Client::new(),
            timeout: options.timeout,
            now: options.seams.now,
            cached: Mutex::new(None),
        }))
    }

    #[must_use]
    pub fn is_app(&self) -> bool {
        matches!(self, Self::App(_))
    }

    /// The bearer token: the personal access token, or an installation token that is reused until five minutes
    /// before it expires. Also what git needs as its password.
    pub async fn token(&self) -> Result<String> {
        match self {
            Self::Pat(token) => Ok(token.clone()),
            Self::App(app) => app.token().await,
        }
    }
}

pub struct AppAuth {
    app_id: String,
    token_url: String,
    key: EncodingKey,
    client: reqwest::Client,
    timeout: Duration,
    now: fn() -> DateTime<Utc>,
    cached: Mutex<Option<(String, DateTime<Utc>)>>,
}

#[derive(Serialize)]
struct Claims<'a> {
    iat: i64,
    exp: i64,
    iss: &'a str,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct InstallationToken {
    token: String,
    expires_at: Option<DateTime<Utc>>,
}

impl AppAuth {
    fn jwt(&self, now: DateTime<Utc>) -> Result<String> {
        let iat = now.timestamp() - 60;
        let claims = Claims {
            iat,
            exp: iat + 540,
            iss: &self.app_id,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &self.key).map_err(|e| {
            ForgeError::Unexpected {
                message: format!("GitHub App JWT: {e}"),
            }
        })
    }

    fn transport_error(&self, error: reqwest::Error) -> ForgeError {
        let message = if error.is_timeout() {
            let host = reqwest::Url::parse(&self.token_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            format!(
                "{host} request timed out after {}s",
                self.timeout.as_secs_f64()
            )
        } else {
            format!("GitHub POST access_tokens: {}", error.without_url())
        };
        ForgeError::Transient {
            message,
            status: None,
        }
    }

    async fn token(&self) -> Result<String> {
        let mut cached = self.cached.lock().await;
        let now = (self.now)();
        if let Some((token, expires_at)) = cached.as_ref()
            && expires_at.timestamp() - REFRESH_MARGIN_SECS > now.timestamp()
        {
            return Ok(token.clone());
        }
        let response = self
            .client
            .post(&self.token_url)
            .timeout(self.timeout)
            .header("authorization", format!("Bearer {}", self.jwt(now)?))
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "bauherr")
            .send()
            .await
            .map_err(|e| self.transport_error(e))?;
        let status = response.status();
        let body = response.text().await.map_err(|e| self.transport_error(e))?;
        if !status.is_success() {
            return Err(ForgeError::from_status(
                ForgeKind::Github,
                "POST",
                "access_tokens",
                status.as_u16(),
                &body,
            ));
        }
        let minted: InstallationToken =
            serde_json::from_str(&body).map_err(|e| ForgeError::Unexpected {
                message: format!("GitHub POST access_tokens: unreadable answer: {e}"),
            })?;
        let expires_at = minted.expires_at.unwrap_or_default();
        *cached = Some((minted.token.clone(), expires_at));
        Ok(minted.token)
    }
}
