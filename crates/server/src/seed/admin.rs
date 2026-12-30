//! The first Admin and the first Workspace of an installation, found or created.

use std::path::PathBuf;

use anyhow::{Context, anyhow, bail};
use chrono::Utc;
use clap::Args;
use serde_json::json;
use sqlx::PgPool;

use crate::api::extract::Role;
use crate::auth::people::{self, AccountChange, NewAccount};
use crate::auth::{accounts, password};
use crate::config::{self, DatabaseConfig, GatewayConfig, Keys, Secret};
use crate::gateway::Gateway;
use crate::secrets;
use crate::settings::llm::{self, LlmInput};
use crate::settings::{Services, workspaces};

const SLUG: &str = "getbauherr";
const REPO: &str = "getbauherr/bauherr";

#[derive(Debug, Args)]
pub struct AdminArgs {
    /// Seals the secrets of the Connections.
    #[arg(long, env = "ENCRYPTION_KEY", hide_env_values = true)]
    encryption_key: Option<Secret>,
    /// A file that holds the encryption key; it wins over `--encryption-key`.
    #[arg(long, env = "ENCRYPTION_KEY_FILE")]
    encryption_key_file: Option<PathBuf>,
    #[command(flatten)]
    database: DatabaseConfig,
    #[command(flatten)]
    gateway: GatewayConfig,
}

/// What the Admin seed reads from its environment.
#[derive(Debug)]
pub struct FirstAdmin {
    pub email: String,
    pub password: Secret,
    pub github_token: Secret,
    pub anthropic_key: Secret,
}

impl FirstAdmin {
    /// `ANTHROPIC_API_KEY` and `BAUHERR_ADMIN_PASSWORD` come from `<name>_FILE` when that is set.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let required = |name: &str| set(name).ok_or_else(|| anyhow!("missing env {name}"));
        let secret = |name: &str| match set(&format!("{name}_FILE")) {
            Some(file) => std::fs::read_to_string(&file)
                .map(|text| Secret::new(text.trim()))
                .with_context(|| format!("{name}_FILE: cannot read {file}")),
            None => required(name).map(Secret::new),
        };
        Ok(Self {
            anthropic_key: secret("ANTHROPIC_API_KEY")?,
            password: secret("BAUHERR_ADMIN_PASSWORD")?,
            email: required("BAUHERR_ADMIN_EMAIL")?.trim().to_lowercase(),
            github_token: Secret::new(required("GITHUB_TOKEN")?),
        })
    }
}

pub(super) async fn run(args: AdminArgs) -> anyhow::Result<()> {
    let input = FirstAdmin::read(|name| std::env::var(name).ok())?;
    let encryption_key = config::read_secret(
        "ENCRYPTION_KEY",
        args.encryption_key.as_ref(),
        args.encryption_key_file.as_deref(),
    )?
    .context("ENCRYPTION_KEY is not set")?;
    let keys = Keys {
        secret_key: Secret::new(""),
        encryption_key,
    };
    let mut gateway = args.gateway;
    gateway.url = gateway.url.filter(|url| !url.trim().is_empty());
    gateway.admin_url = gateway.admin_url.filter(|url| !url.trim().is_empty());
    let pool = crate::db::connect(&args.database)
        .await
        .context("cannot connect to the database")?;
    let gateway = Gateway::new(&gateway);
    let services = Services {
        pool: &pool,
        keys: &keys,
        gateway: &gateway,
        now: Utc::now(),
    };
    let workspace = first_admin(&services, &input).await?;
    println!("seeded workspace {workspace}");
    Ok(())
}

/// Finds or creates the Admin, the Workspace, its Connections and the Product; a repeat only resets the
/// password and role of the Admin. Returns the Workspace.
pub async fn first_admin(sv: &Services<'_>, input: &FirstAdmin) -> anyhow::Result<i64> {
    let admin = admin(sv, input).await?;
    let found: Option<i64> = sqlx::query_scalar("SELECT id FROM workspaces WHERE slug = $1")
        .bind(SLUG)
        .fetch_optional(sv.pool)
        .await?;
    let workspace = match found {
        Some(id) => id,
        None => workspaces::create(sv, admin, SLUG, SLUG).await?.id,
    };
    if sv.gateway.enabled() {
        sv.gateway.ensure_session_key(SLUG, false).await?;
    }
    let github = github(sv, workspace, &input.github_token).await?;
    anthropic(sv, workspace, &input.anthropic_key).await?;
    product(sv.pool, workspace, github).await?;
    Ok(workspace)
}

async fn admin(sv: &Services<'_>, input: &FirstAdmin) -> anyhow::Result<i64> {
    if input.password.expose().chars().count() < 3 {
        bail!("The following field is invalid: password");
    }
    let hash = password::hash(input.password.expose())?;
    let Some(found) = accounts::find_by_email(sv.pool, &input.email).await? else {
        let new = NewAccount {
            email: &input.email,
            role: Role::Admin,
            password_hash: Some(hash),
            oidc_subject: None,
            workspaces: &[],
            assignments: &[],
        };
        return Ok(people::create(sv.pool, &new, sv.now).await?.id);
    };
    let change = AccountChange {
        role: Some(Role::Admin),
        ..AccountChange::default()
    };
    people::update(sv.pool, found.id, &change, sv.now).await?;
    sqlx::query(
        "UPDATE accounts SET password_hash = $2, password_salt = NULL, updated_at = $3 WHERE id = $1",
    )
    .bind(found.id)
    .bind(hash)
    .bind(sv.now)
    .execute(sv.pool)
    .await?;
    Ok(found.id)
}

async fn connection(pool: &PgPool, workspace: i64, name: &str) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT id FROM connections WHERE workspace_id = $1 AND name = $2 LIMIT 1")
        .bind(workspace)
        .bind(name)
        .fetch_optional(pool)
        .await
}

async fn github(sv: &Services<'_>, workspace: i64, token: &Secret) -> anyhow::Result<i64> {
    if let Some(id) = connection(sv.pool, workspace, "github").await? {
        return Ok(id);
    }
    let capabilities = json!({
        "attachments": false, "nativeSubTickets": true, "nativeBlocking": true, "webhooks": false,
    });
    let id = sqlx::query_scalar(
        "INSERT INTO connections (workspace_id, name, kind, secret, capabilities)
         VALUES ($1, 'github', 'github', $2, $3) RETURNING id",
    )
    .bind(workspace)
    .bind(secrets::encrypt(sv.keys, token.expose())?)
    .bind(capabilities)
    .fetch_one(sv.pool)
    .await?;
    Ok(id)
}

async fn anthropic(sv: &Services<'_>, workspace: i64, key: &Secret) -> anyhow::Result<()> {
    if connection(sv.pool, workspace, "anthropic").await?.is_none() {
        let input = LlmInput {
            name: "anthropic".to_owned(),
            provider: "anthropic".to_owned(),
            secret: key.clone(),
            ..LlmInput::default()
        };
        llm::save(sv, workspace, &input).await?;
    }
    Ok(())
}

async fn product(pool: &PgPool, workspace: i64, github: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO products (workspace_id, name, slug) VALUES ($1, 'bauherr', 'bauherr')
         ON CONFLICT (workspace_id, slug) DO NOTHING",
    )
    .bind(workspace)
    .execute(pool)
    .await?;
    let product: i64 =
        sqlx::query_scalar("SELECT id FROM products WHERE workspace_id = $1 AND slug = 'bauherr'")
            .bind(workspace)
            .fetch_one(pool)
            .await?;
    sqlx::query(
        "INSERT INTO repositories (workspace_id, product_id, full_name)
         SELECT $1, $2, $3 WHERE NOT EXISTS
           (SELECT 1 FROM repositories WHERE workspace_id = $1 AND full_name = $3)",
    )
    .bind(workspace)
    .bind(product)
    .bind(REPO)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO ticket_sources (workspace_id, product_id, connection_id, repo)
         SELECT $1, $2, $3, $4 WHERE NOT EXISTS
           (SELECT 1 FROM ticket_sources WHERE workspace_id = $1 AND product_id = $2 AND repo = $4)",
    )
    .bind(workspace)
    .bind(product)
    .bind(github)
    .bind(REPO)
    .execute(pool)
    .await?;
    Ok(())
}
