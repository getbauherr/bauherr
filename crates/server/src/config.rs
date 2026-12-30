use std::convert::Infallible;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, bail};
#[cfg(feature = "fake-forge")]
use clap::builder::FalseyValueParser;
use clap::{Args, Parser};

const DEFAULT_PUBLIC_URL: &str = "http://localhost:3000";

/// A value that never shows in logs or `Debug` output.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl FromStr for Secret {
    type Err = Infallible;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self(value.to_owned()))
    }
}

/// The two keys every process needs, read once at start.
#[derive(Debug, Clone)]
pub struct Keys {
    /// Signs request file and picture links. `SECRET_KEY`, else the old `PAYLOAD_SECRET`.
    pub secret_key: Secret,
    /// Seed of the AES key for secrets at rest.
    pub encryption_key: Secret,
}

#[derive(Debug, Clone, Args)]
pub struct DatabaseConfig {
    #[arg(long, env = "DATABASE_URL", hide_env_values = true)]
    pub database_url: Secret,
    #[arg(long, env = "DATABASE_POOL_MAX", default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..))]
    pub database_pool_max: u32,
    #[arg(long, env = "DATABASE_POOL_TIMEOUT_MS", default_value_t = 10_000, value_parser = clap::value_parser!(u64).range(1..))]
    pub database_pool_timeout_ms: u64,
}

#[derive(Debug, Clone, Args)]
pub struct OidcConfig {
    #[arg(id = "oidc_issuer", long = "oidc-issuer", env = "OIDC_ISSUER")]
    pub issuer: Option<String>,
    #[arg(id = "oidc_client_id", long = "oidc-client-id", env = "OIDC_CLIENT_ID")]
    pub client_id: Option<String>,
    #[arg(
        id = "oidc_client_secret",
        long = "oidc-client-secret",
        env = "OIDC_CLIENT_SECRET",
        hide_env_values = true
    )]
    client_secret: Option<Secret>,
    #[arg(
        id = "oidc_client_secret_file",
        long = "oidc-client-secret-file",
        env = "OIDC_CLIENT_SECRET_FILE"
    )]
    client_secret_file: Option<PathBuf>,
    /// Name on the sign-in button; the issuer host when unset.
    #[arg(
        id = "oidc_display_name",
        long = "oidc-display-name",
        env = "OIDC_DISPLAY_NAME"
    )]
    pub display_name: Option<String>,
    #[arg(
        id = "oidc_role_claim",
        long = "oidc-role-claim",
        env = "OIDC_ROLE_CLAIM",
        default_value = "realm_access.roles"
    )]
    pub role_claim: String,
    #[arg(
        id = "oidc_admin_role",
        long = "oidc-admin-role",
        env = "OIDC_ADMIN_ROLE",
        default_value = "bauherr-admin"
    )]
    pub admin_role: String,
    #[arg(
        id = "oidc_product_owner_role",
        long = "oidc-product-owner-role",
        env = "OIDC_PRODUCT_OWNER_ROLE"
    )]
    pub product_owner_role: Option<String>,
    #[arg(
        id = "oidc_bauherr_role",
        long = "oidc-bauherr-role",
        env = "OIDC_BAUHERR_ROLE"
    )]
    pub bauherr_role: Option<String>,
    #[arg(
        id = "oidc_workspace_claim",
        long = "oidc-workspace-claim",
        env = "OIDC_WORKSPACE_CLAIM",
        default_value = "groups"
    )]
    pub workspace_claim: String,
    /// Accepts an issuer over plain http. Test builds only.
    #[cfg(feature = "fake-forge")]
    #[arg(
        id = "e2e_oidc_insecure",
        long = "e2e-oidc-insecure",
        env = "BAUHERR_E2E_OIDC_INSECURE",
        value_parser = FalseyValueParser::new()
    )]
    pub insecure: bool,
}

impl OidcConfig {
    /// `OIDC_CLIENT_SECRET`; the file wins when both are set.
    pub fn client_secret(&self) -> anyhow::Result<Option<Secret>> {
        read_secret(
            "OIDC_CLIENT_SECRET",
            self.client_secret.as_ref(),
            self.client_secret_file.as_deref(),
        )
    }
}

#[derive(Debug, Clone, Args)]
pub struct GatewayConfig {
    /// Where model calls go; unset means no model is connected.
    #[arg(id = "gateway_url", long = "gateway-url", env = "GATEWAY_URL")]
    pub url: Option<String>,
    /// Admin API of the gateway; unset switches gateway management off.
    #[arg(
        id = "gateway_admin_url",
        long = "gateway-admin-url",
        env = "GATEWAY_ADMIN_URL"
    )]
    pub admin_url: Option<String>,
    #[arg(
        id = "gateway_admin_timeout_ms",
        long = "gateway-admin-timeout-ms",
        env = "GATEWAY_ADMIN_TIMEOUT_MS",
        default_value_t = 10_000
    )]
    pub admin_timeout_ms: u64,
    #[arg(
        id = "gateway_public_url",
        long = "gateway-public-url",
        env = "GATEWAY_PUBLIC_URL"
    )]
    public_url: Option<String>,
    #[arg(
        id = "gateway_port",
        long = "gateway-port",
        env = "GATEWAY_PORT",
        default_value_t = 4000
    )]
    pub port: u16,
    #[arg(
        id = "gateway_config_dir",
        long = "gateway-config-dir",
        env = "GATEWAY_CONFIG_DIR",
        default_value = "/gateway"
    )]
    pub config_dir: PathBuf,
    /// Request log of the gateway; unset switches cost measuring and log pruning off.
    #[arg(
        id = "gateway_database_url",
        long = "gateway-database-url",
        env = "GATEWAY_DATABASE_URL",
        hide_env_values = true
    )]
    pub database_url: Option<Secret>,
    #[arg(id = "gateway_ui_url", long = "gateway-ui-url", env = "GATEWAY_UI_URL")]
    pub ui_url: Option<String>,
    /// Budget of an owner session key per 30 days.
    #[arg(
        id = "session_budget_usd", long = "session-budget-usd",
        env = "SESSION_BUDGET_USD",
        default_value_t = 100,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    pub session_budget_usd: u32,
    #[arg(
        id = "session_key_file",
        long = "session-key-file",
        env = "BAUHERR_SESSION_KEY_FILE"
    )]
    pub session_key_file: Option<PathBuf>,
    #[arg(
        id = "request_log_retention_days", long = "request-log-retention-days",
        env = "BAUHERR_REQUEST_LOG_RETENTION_DAYS",
        default_value_t = 180,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    pub request_log_retention_days: u32,
    /// `0` switches the hourly price refresh off.
    #[arg(
        id = "prices_refresh",
        long = "prices-refresh",
        env = "BAUHERR_PRICES_REFRESH",
        default_value = "1"
    )]
    prices_refresh: String,
    #[arg(
        id = "prices_url",
        long = "prices-url",
        env = "BAUHERR_PRICES_URL",
        default_value = "https://raw.githubusercontent.com/agentgateway/agentgateway/main/catalog/model-catalog.json"
    )]
    pub prices_url: String,
}

impl GatewayConfig {
    /// The address agents reach the gateway at, without a trailing slash.
    pub fn public_url(&self) -> String {
        match &self.public_url {
            Some(url) => url.trim_end_matches('/').to_owned(),
            None => format!("http://127.0.0.1:{}", self.port),
        }
    }

    pub fn prices_refresh(&self) -> bool {
        self.prices_refresh != "0"
    }
}

/// Every setting the server and the worker read from the environment. A flag given twice takes the last value.
#[derive(Debug, Clone, Parser)]
#[command(args_override_self = true)]
pub struct Config {
    #[command(flatten)]
    pub database: DatabaseConfig,
    #[arg(long, env = "SECRET_KEY", hide_env_values = true)]
    secret_key: Option<Secret>,
    #[arg(long, env = "SECRET_KEY_FILE")]
    secret_key_file: Option<PathBuf>,
    #[arg(long, env = "PAYLOAD_SECRET", hide_env_values = true)]
    payload_secret: Option<Secret>,
    #[arg(long, env = "PAYLOAD_SECRET_FILE")]
    payload_secret_file: Option<PathBuf>,
    #[arg(long, env = "ENCRYPTION_KEY", hide_env_values = true)]
    encryption_key: Option<Secret>,
    #[arg(long, env = "ENCRYPTION_KEY_FILE")]
    encryption_key_file: Option<PathBuf>,
    #[arg(long, env = "PORT", default_value_t = 3000)]
    pub port: u16,
    #[arg(long, env = "PUBLIC_URL")]
    public_url: Option<String>,
    /// The built SPA.
    #[arg(long, env = "WEB_DIST", default_value = "web/dist")]
    pub web_dist: PathBuf,
    #[arg(long, env = "LOG_LEVEL", default_value = "info")]
    pub log_level: String,
    /// Proxies in front of the server whose `x-forwarded-for` entry is trusted; 0 switches the sign-in limit
    /// per address off.
    #[arg(long, env = "TRUSTED_PROXY_HOPS", default_value_t = 1)]
    pub trusted_proxy_hops: u32,
    #[arg(long, env = "LOGIN_IP_MAX_ATTEMPTS", default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..))]
    pub login_ip_max_attempts: u32,
    #[arg(
        long = "bauherr-version",
        env = "BAUHERR_VERSION",
        default_value = "dev"
    )]
    version: String,
    #[arg(long, env = "BAUHERR_REVISION", default_value = "unknown")]
    revision: String,
    #[arg(long, env = "BAUHERR_BUILD_DATE")]
    pub build_date: Option<String>,
    /// Runs the Runner works on at once.
    #[arg(long, env = "BAUHERR_MAX_RUNS", default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..))]
    pub max_runs: u32,
    /// The `claude` CLI the Runner starts; a bare name is looked up on the path.
    #[arg(long, env = "BAUHERR_CLAUDE_BIN", default_value = "claude")]
    pub claude_bin: PathBuf,
    /// Clone address root instead of the forge's own; for a local git server.
    #[arg(long, env = "BAUHERR_GIT_BASE_URL")]
    pub git_base_url: Option<String>,
    /// Skills and `pack.yaml`.
    #[arg(long, env = "BAUHERR_PACK_DIR", default_value = "pack")]
    pub pack_dir: PathBuf,
    /// Repository that takes tickets about the factory itself.
    #[arg(
        long,
        env = "BAUHERR_FACTORY_REPO",
        default_value = "getbauherr/bauherr"
    )]
    pub factory_repo: String,
    /// Forge login of the factory when an account names none.
    #[arg(long, env = "BAUHERR_BOT_LOGIN")]
    pub bot_login: Option<String>,
    /// Swaps the forge and the models for fakes. Test builds only.
    #[cfg(feature = "fake-forge")]
    #[arg(long, env = "BAUHERR_E2E_FAKE_FORGE", value_parser = FalseyValueParser::new())]
    pub e2e_fake_forge: bool,
    #[command(flatten)]
    pub oidc: OidcConfig,
    #[command(flatten)]
    pub gateway: GatewayConfig,
}

impl Config {
    /// Reads an empty optional variable as unset, as compose files pass `${NAME:-}`.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for value in [
            &mut self.public_url,
            &mut self.build_date,
            &mut self.git_base_url,
            &mut self.bot_login,
            &mut self.oidc.issuer,
            &mut self.oidc.client_id,
            &mut self.oidc.display_name,
            &mut self.oidc.product_owner_role,
            &mut self.oidc.bauherr_role,
            &mut self.gateway.url,
            &mut self.gateway.admin_url,
            &mut self.gateway.public_url,
            &mut self.gateway.ui_url,
        ] {
            if value.as_deref().is_some_and(|text| text.trim().is_empty()) {
                *value = None;
            }
        }
        if self
            .gateway
            .database_url
            .as_ref()
            .is_some_and(|url| url.expose().trim().is_empty())
        {
            self.gateway.database_url = None;
        }
        self
    }

    /// `SECRET_KEY` and `ENCRYPTION_KEY`; a `_FILE` variable wins over the plain one.
    pub fn keys(&self) -> anyhow::Result<Keys> {
        let secret_key = match read_secret(
            "SECRET_KEY",
            self.secret_key.as_ref(),
            self.secret_key_file.as_deref(),
        )? {
            Some(key) => Some(key),
            None => read_secret(
                "PAYLOAD_SECRET",
                self.payload_secret.as_ref(),
                self.payload_secret_file.as_deref(),
            )?,
        };
        let encryption_key = read_secret(
            "ENCRYPTION_KEY",
            self.encryption_key.as_ref(),
            self.encryption_key_file.as_deref(),
        )?;
        let (Some(secret_key), Some(encryption_key)) = (secret_key, encryption_key) else {
            bail!("missing secret: set SECRET_KEY and ENCRYPTION_KEY");
        };
        Ok(Keys {
            secret_key,
            encryption_key,
        })
    }

    /// `dev` when the build names no version.
    pub fn version(&self) -> &str {
        if self.version.is_empty() {
            "dev"
        } else {
            &self.version
        }
    }

    /// The first 7 characters of the revision; `unknown` when the build names none.
    pub fn commit(&self) -> &str {
        if self.revision.is_empty() {
            return "unknown";
        }
        self.revision
            .char_indices()
            .nth(7)
            .map_or(&self.revision, |(end, _)| &self.revision[..end])
    }

    /// The address people open; cookies, redirects and posted links are built from it.
    pub fn public_url(&self) -> &str {
        self.public_url.as_deref().unwrap_or(DEFAULT_PUBLIC_URL)
    }

    /// Whether `PUBLIC_URL` was given: OIDC sign-in stays off on the default.
    pub fn public_url_is_set(&self) -> bool {
        self.public_url.is_some()
    }

    /// Scheme, host and port of `PUBLIC_URL` the way a browser writes an `Origin` header.
    pub fn public_origin(&self) -> String {
        let url = self.public_url().trim().to_ascii_lowercase();
        let (scheme, rest) = url.split_once("://").unwrap_or(("http", &url));
        let host = rest.split('/').next().unwrap_or_default();
        let default_port = if scheme == "https" { ":443" } else { ":80" };
        let host = host.strip_suffix(default_port).unwrap_or(host);
        format!("{scheme}://{host}")
    }
}

/// The trimmed content of `file` when one is named, else `value`; nothing when that is empty.
pub fn read_secret(
    name: &str,
    value: Option<&Secret>,
    file: Option<&Path>,
) -> anyhow::Result<Option<Secret>> {
    let text = match file.filter(|path| !path.as_os_str().is_empty()) {
        Some(path) => std::fs::read_to_string(path)
            .with_context(|| format!("{name}_FILE: cannot read {}", path.display()))?
            .trim()
            .to_owned(),
        None => value
            .map(|secret| secret.expose().to_owned())
            .unwrap_or_default(),
    };
    Ok(Some(text).filter(|text| !text.is_empty()).map(Secret))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const REQUIRED: [&str; 3] = ["bauherr", "--database-url", "postgres://u:p@db/bauherr"];

    fn parse(extra: &[&str]) -> Config {
        Config::try_parse_from(REQUIRED.iter().chain(extra))
            .unwrap()
            .normalized()
    }

    #[test]
    fn defaults_follow_the_env_tables() {
        let config = parse(&[]);
        assert_eq!(config.port, 3000);
        assert_eq!(config.public_url(), "http://localhost:3000");
        assert!(!config.public_url_is_set());
        assert!(!parse(&["--public-url", ""]).public_url_is_set());
        assert!(parse(&["--public-url", "http://localhost:3000"]).public_url_is_set());
        assert_eq!(config.database.database_pool_max, 20);
        assert_eq!(config.database.database_pool_timeout_ms, 10_000);
        assert_eq!(config.trusted_proxy_hops, 1);
        assert_eq!(config.login_ip_max_attempts, 10);
        assert_eq!(config.max_runs, 2);
        assert_eq!(config.factory_repo, "getbauherr/bauherr");
        assert_eq!(config.oidc.role_claim, "realm_access.roles");
        assert_eq!(config.oidc.admin_role, "bauherr-admin");
        assert_eq!(config.oidc.workspace_claim, "groups");
        assert_eq!(config.gateway.public_url(), "http://127.0.0.1:4000");
        assert_eq!(config.gateway.config_dir, PathBuf::from("/gateway"));
        assert_eq!(config.gateway.session_budget_usd, 100);
        assert_eq!(config.gateway.request_log_retention_days, 180);
        assert!(config.gateway.prices_refresh());
        assert_eq!((config.version(), config.commit()), ("dev", "unknown"));
    }

    #[test]
    fn a_setting_out_of_range_is_refused_at_start() {
        for bad in [
            ["--database-pool-max", "0"],
            ["--max-runs", "0"],
            ["--max-runs", "two"],
        ] {
            assert!(Config::try_parse_from(REQUIRED.iter().chain(&bad)).is_err());
        }
    }

    #[test]
    fn an_empty_optional_value_counts_as_unset() {
        let config = parse(&[
            "--oidc-issuer",
            "",
            "--gateway-url",
            " ",
            "--gateway-public-url",
            "",
            "--gateway-database-url",
            "",
            "--bauherr-version",
            "",
            "--revision",
            "",
        ]);
        assert_eq!(config.oidc.issuer, None);
        assert_eq!(config.gateway.url, None);
        assert_eq!(config.gateway.database_url, None);
        assert_eq!(config.gateway.public_url(), "http://127.0.0.1:4000");
        assert_eq!((config.version(), config.commit()), ("dev", "unknown"));
    }

    #[test]
    fn the_commit_is_the_first_seven_characters() {
        let config = parse(&["--revision", "7e7b712c0ffee", "--bauherr-version", "0.7.0"]);
        assert_eq!((config.version(), config.commit()), ("0.7.0", "7e7b712"));
        assert_eq!(parse(&["--revision", "abc"]).commit(), "abc");
    }

    #[test]
    fn the_secret_key_falls_back_to_the_payload_secret() {
        let keys = parse(&["--payload-secret", "old", "--encryption-key", "k"])
            .keys()
            .unwrap();
        assert_eq!(keys.secret_key.expose(), "old");
        let keys = parse(&[
            "--secret-key",
            "new",
            "--payload-secret",
            "old",
            "--encryption-key",
            "k",
        ])
        .keys()
        .unwrap();
        assert_eq!(keys.secret_key.expose(), "new");
        assert_eq!(keys.encryption_key.expose(), "k");
    }

    #[test]
    fn a_secret_file_wins_and_is_trimmed() {
        let file = std::env::temp_dir().join(format!("bauherr-secret-{}", std::process::id()));
        std::fs::write(&file, "from-file\n").unwrap();
        let path = file.to_str().unwrap();
        let config = parse(&[
            "--secret-key",
            "plain",
            "--secret-key-file",
            path,
            "--encryption-key",
            "k",
            "--oidc-client-secret-file",
            path,
        ]);
        assert_eq!(config.keys().unwrap().secret_key.expose(), "from-file");
        assert_eq!(
            config.oidc.client_secret().unwrap().unwrap().expose(),
            "from-file"
        );
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_missing_key_or_an_unreadable_file_stops_the_start() {
        assert!(parse(&["--secret-key", "s"]).keys().is_err());
        assert!(parse(&["--encryption-key", "k"]).keys().is_err());
        let gone = parse(&[
            "--secret-key-file",
            "/nonexistent/secret",
            "--encryption-key",
            "k",
        ]);
        assert!(
            gone.keys()
                .unwrap_err()
                .to_string()
                .contains("SECRET_KEY_FILE")
        );
    }

    #[test]
    fn secrets_do_not_show_in_debug_output() {
        let config = parse(&["--secret-key", "hunter2", "--encryption-key", "hunter3"]);
        let mut shown = Vec::new();
        write!(shown, "{config:?} {:?}", config.keys().unwrap()).unwrap();
        let shown = String::from_utf8(shown).unwrap();
        assert!(!shown.contains("hunter"));
        assert!(!shown.contains("u:p@db"));
    }

    #[test]
    fn the_public_origin_is_what_a_browser_sends() {
        let cases = [
            ("http://localhost:3000", "http://localhost:3000"),
            (
                "https://Bauherr.example.com/",
                "https://bauherr.example.com",
            ),
            (
                "https://bauherr.example.com:443/app",
                "https://bauherr.example.com",
            ),
            (
                "http://bauherr.example.com:80",
                "http://bauherr.example.com",
            ),
            (
                "https://bauherr.example.com:8443",
                "https://bauherr.example.com:8443",
            ),
        ];
        for (public_url, origin) in cases {
            assert_eq!(parse(&["--public-url", public_url]).public_origin(), origin);
        }
    }
}
