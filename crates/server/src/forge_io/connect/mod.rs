mod input;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bauherr_forge::github::{Auth, Github, GithubConfig};
use bauherr_forge::gitlab::{Gitlab, GitlabConfig};
use bauherr_forge::http::{Options, Shared};
use bauherr_forge::{Forge, ForgeError, ForgeKind};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

pub use input::{
    ConnectionInput, FieldError, connection_input, credential_name, forge_config, is_github_app,
    web_origin,
};

use crate::config::{Keys, Secret};
use crate::error::ApiError;
use crate::secrets::SecretError;
use crate::state::Forges;

const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("connection {0} has no secret")]
    NoSecret(i64),
    #[error("{0}")]
    BaseUrl(&'static str),
    #[error("Connection invalid.")]
    Fields(Vec<FieldError>),
    #[error(
        "the installation can not read any repository; add repositories to the App installation"
    )]
    NoRepositories,
    #[error(transparent)]
    Forge(#[from] ForgeError),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<ConnectError> for ApiError {
    fn from(error: ConnectError) -> Self {
        match error {
            ConnectError::BaseUrl(_) => Self::Invalid(error.to_string()),
            ConnectError::Fields(fields) => Self::Invalid(match fields.len() {
                1 => "1 field needs attention".to_owned(),
                n => format!("{n} fields need attention"),
            }),
            other => Self::Internal(Box::new(other)),
        }
    }
}

/// Tighter limits than the forge kit's defaults, for calls a person waits on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub max_retries: Option<u32>,
    pub timeout: Option<Duration>,
}

#[derive(PartialEq, Eq, Hash)]
struct AppKey {
    connection: i64,
    app_id: String,
    installation_id: String,
    secret: [u8; 32],
}

/// Builds the forge client of a Connection. One per process: it holds the rate budgets, the `ETag` cache and the
/// GitHub App clients, so an installation token is fetched once and reused.
pub struct Connector {
    pool: PgPool,
    keys: Arc<Keys>,
    shared: Arc<Shared>,
    apps: Mutex<HashMap<AppKey, Arc<Github>>>,
    #[cfg(feature = "fake-forge")]
    fake: Option<Arc<bauherr_forge::fake::FakeForge>>,
}

impl Connector {
    #[must_use]
    pub fn new(pool: PgPool, keys: Arc<Keys>) -> Self {
        Self {
            pool,
            keys,
            shared: Arc::default(),
            apps: Mutex::default(),
            #[cfg(feature = "fake-forge")]
            fake: None,
        }
    }

    /// Answers every Connection with `fake`, as `BAUHERR_E2E_FAKE_FORGE` does.
    #[cfg(feature = "fake-forge")]
    #[must_use]
    pub fn with_fake(mut self, fake: Arc<bauherr_forge::fake::FakeForge>) -> Self {
        self.fake = Some(fake);
        self
    }

    fn options(connection: &ConnectionInput, limits: Limits) -> Options {
        let mut options = Options {
            budget_key: Some(connection.id.to_string()),
            ..Options::default()
        };
        if let Some(retries) = limits.max_retries {
            options.max_retries = retries;
        }
        if let Some(timeout) = limits.timeout.filter(|t| !t.is_zero()) {
            options.timeout = timeout;
        }
        options
    }

    fn github(
        &self,
        connection: &ConnectionInput,
        secret: &Secret,
        limits: Limits,
    ) -> Result<Arc<Github>, ForgeError> {
        let api_url = connection
            .config
            .get("apiUrl")
            .and_then(|v| v.as_str())
            .filter(|url| !url.is_empty());
        let options = Self::options(connection, limits);
        let app = ["appId", "installationId"].map(|key| {
            connection
                .config
                .get(key)
                .and_then(|v| v.as_str())
                .filter(|id| !id.is_empty())
        });
        let [Some(app_id), Some(installation_id)] = app else {
            let auth = Auth::pat(secret.expose());
            return Ok(Arc::new(Github::new(
                GithubConfig {
                    api_url: api_url.map(str::to_owned),
                    auth,
                    options,
                },
                Arc::clone(&self.shared),
            )));
        };
        let key = AppKey {
            connection: connection.id,
            app_id: app_id.to_owned(),
            installation_id: installation_id.to_owned(),
            secret: Sha256::digest(secret.expose().as_bytes()).into(),
        };
        let cached = limits == Limits::default();
        if cached
            && let Some(known) = self
                .apps
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
        {
            return Ok(Arc::clone(known));
        }
        let auth = Auth::app(app_id, installation_id, secret.expose(), api_url, &options)?;
        let github = Arc::new(Github::new(
            GithubConfig {
                api_url: api_url.map(str::to_owned),
                auth,
                options,
            },
            Arc::clone(&self.shared),
        ));
        if cached {
            self.apps
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, Arc::clone(&github));
        }
        Ok(github)
    }

    /// The client of a Connection. The rate budget is kept under the Connection id.
    pub fn build(
        &self,
        connection: &ConnectionInput,
        limits: Limits,
    ) -> Result<Arc<dyn Forge>, ConnectError> {
        #[cfg(feature = "fake-forge")]
        if let Some(fake) = &self.fake {
            return Ok(fake.clone());
        }
        let secret = connection
            .secret
            .as_ref()
            .ok_or(ConnectError::NoSecret(connection.id))?;
        if connection.kind == ForgeKind::Gitlab {
            return Ok(Arc::new(Gitlab::new(
                GitlabConfig {
                    base_url: Some(web_origin(connection.kind, &connection.config)?),
                    token: secret.expose().to_owned(),
                    options: Self::options(connection, limits),
                },
                Arc::clone(&self.shared),
            )));
        }
        Ok(self.github(connection, secret, limits)?)
    }

    /// The password git needs: an installation token for a GitHub App, the personal access token otherwise.
    pub async fn git_token(&self, connection: &ConnectionInput) -> Result<String, ConnectError> {
        let secret = connection
            .secret
            .as_ref()
            .ok_or(ConnectError::NoSecret(connection.id))?;
        if is_github_app(connection.kind, &connection.config) {
            Ok(self
                .github(connection, secret, Limits::default())?
                .auth()
                .token()
                .await?)
        } else {
            Ok(secret.expose().to_owned())
        }
    }

    /// Checks that the credentials work: an App must see a repository, a token must name its user.
    pub async fn verify(&self, connection: &ConnectionInput) -> Result<(), ConnectError> {
        let limits = Limits {
            max_retries: Some(0),
            timeout: Some(VERIFY_TIMEOUT),
        };
        let forge = self.build(connection, limits)?;
        if is_github_app(connection.kind, &connection.config) {
            if forge.list_repositories().await?.is_empty() {
                return Err(ConnectError::NoRepositories);
            }
        } else {
            forge.whoami().await?;
        }
        Ok(())
    }
}

#[async_trait]
impl Forges for Connector {
    async fn forge(&self, connection_id: i64) -> Result<Arc<dyn Forge>, ApiError> {
        let connection = connection_input(&self.pool, &self.keys, connection_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        Ok(self.build(&connection, Limits::default())?)
    }
}
