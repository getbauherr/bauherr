#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use bauherr_server::config::{Config, GatewayConfig, Keys, Secret};
use bauherr_server::gateway::Gateway;
use bauherr_server::secrets;
use clap::Parser;
use serde_json::Value;
use sqlx::{ConnectOptions, PgPool};

pub fn keys() -> Keys {
    Keys {
        secret_key: Secret::new("test-secret"),
        encryption_key: Secret::new("test-key"),
    }
}

pub fn seal(plain: &str) -> String {
    secrets::encrypt(&keys(), plain).unwrap()
}

/// The gateway settings with `flags` on top of the defaults, for example `["--gateway-url", "http://gw"]`.
pub fn gateway_config(config_dir: &Path, flags: &[&str]) -> GatewayConfig {
    let dir = config_dir.to_str().unwrap();
    Config::try_parse_from(
        [
            "bauherr",
            "--database-url",
            "postgres://unused",
            "--gateway-config-dir",
            dir,
        ]
        .iter()
        .chain(flags),
    )
    .unwrap()
    .normalized()
    .gateway
}

pub fn gateway(config_dir: &Path, flags: &[&str]) -> Gateway {
    let mut gateway = Gateway::new(&gateway_config(config_dir, flags));
    gateway.retry_base = std::time::Duration::from_millis(1);
    gateway
}

/// The URL of the database `pool` is connected to.
pub fn database_url(pool: &PgPool) -> String {
    pool.connect_options().to_url_lossy().to_string()
}

pub async fn workspace(pool: &PgPool, slug: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO workspaces (name, slug) VALUES ($1, $1) RETURNING id")
        .bind(slug)
        .fetch_one(pool)
        .await
        .unwrap()
}

pub async fn llm_connection(
    pool: &PgPool,
    workspace: i64,
    provider: &str,
    slug: &str,
    config: &Value,
    secret: Option<&str>,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO connections (workspace_id, name, kind, provider, slug, config, secret)
         VALUES ($1, $3, 'llm-provider', $2, $3, $4, $5) RETURNING id",
    )
    .bind(workspace)
    .bind(provider)
    .bind(slug)
    .bind(config)
    .bind(secret.map(seal))
    .fetch_one(pool)
    .await
    .unwrap()
}
