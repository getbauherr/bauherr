//! `bauherr seed`: the demo and end-to-end fixtures, and the fake forge and models they stand on.

mod bulk;
mod db;
mod engine;
pub mod fake;
mod history;
mod llm;
mod png;
mod scenario;
mod tickets;
mod workspaces;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use clap::Args;
use sqlx::PgPool;

pub use self::llm::{FakeLlm, FakeRetroModel};
use crate::auth::password;
use crate::config::{self, DatabaseConfig, Keys, Secret};

#[derive(Debug, Args)]
pub struct SeedArgs {
    /// `e2e`, or `bulk` for the large Product alone.
    name: String,
    /// The e-mail of the account the end-to-end tests sign in with.
    #[arg(long, env = "E2E_EMAIL")]
    email: String,
    /// A file that holds its password.
    #[arg(long, env = "E2E_PASSWORD_FILE")]
    password_file: PathBuf,
    /// Seals the secrets of the seeded Connections.
    #[arg(long, env = "ENCRYPTION_KEY", hide_env_values = true)]
    encryption_key: Option<Secret>,
    /// A file that holds the encryption key; it wins over `--encryption-key`.
    #[arg(long, env = "ENCRYPTION_KEY_FILE")]
    encryption_key_file: Option<PathBuf>,
    #[command(flatten)]
    database: DatabaseConfig,
}

/// The account the fixtures are built around.
pub struct Login {
    pub email: String,
    pub password: Secret,
}

/// The `seed` subcommand: fills a migrated, empty database.
pub async fn run(args: SeedArgs) -> anyhow::Result<()> {
    let encryption_key = config::read_secret(
        "ENCRYPTION_KEY",
        args.encryption_key.as_ref(),
        args.encryption_key_file.as_deref(),
    )?
    .context("ENCRYPTION_KEY is not set")?;
    let password = std::fs::read_to_string(&args.password_file)
        .with_context(|| format!("cannot read {}", args.password_file.display()))?;
    let login = Login {
        email: args.email,
        password: Secret::new(password.trim()),
    };
    let keys = Arc::new(Keys {
        secret_key: Secret::new(""),
        encryption_key,
    });
    let pool = crate::db::connect(&args.database)
        .await
        .context("cannot connect to the database")?;
    match args.name.as_str() {
        "e2e" => e2e(&pool, keys, &login).await?,
        "bulk" => bulk(&pool, keys, &login).await?,
        other => bail!("there is no seed {other}: use e2e or bulk"),
    }
    println!("seeded");
    Ok(())
}

async fn refuse_used(pool: &PgPool) -> anyhow::Result<()> {
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspaces) OR EXISTS (SELECT 1 FROM accounts)",
    )
    .fetch_one(pool)
    .await?;
    if used {
        bail!("bauherr seed needs an empty database: this one already has Workspaces or accounts");
    }
    Ok(())
}

/// The large Product (2,806 Tickets) with its Product owner.
pub async fn bulk(pool: &PgPool, keys: Arc<Keys>, login: &Login) -> anyhow::Result<()> {
    refuse_used(pool).await?;
    let db = db::Db::new(pool.clone(), keys, password::hash(login.password.expose())?);
    bulk::seed(&db).await
}

/// Everything the end-to-end tests stand on.
pub async fn e2e(pool: &PgPool, keys: Arc<Keys>, login: &Login) -> anyhow::Result<()> {
    refuse_used(pool).await?;
    let db = db::Db::new(pool.clone(), keys, password::hash(login.password.expose())?);
    let email = login.email.trim().to_lowercase();
    let acme = workspaces::accounts_and_settings(&db, &email).await?;
    scenario::factory(&db).await?;
    tickets::seed(&db).await?;
    scenario::request_list(&db).await?;
    workspaces::connect(&db).await?;
    bulk::seed(&db).await?;
    workspaces::someday(&db).await?;
    scenario::board_relations(&db).await?;
    scenario::board_lanes(&db).await?;
    workspaces::memory_editor(&db).await?;
    workspaces::readiness(&db).await?;
    workspaces::releases_check(&db).await?;
    workspaces::requests(&db).await?;
    workspaces::requests_switch(&db).await?;
    scenario::handover(&db).await?;
    scenario::stages(&db).await?;
    history::insights(&db).await?;
    workspaces::ticket_relations(&db).await?;
    history::retro(&db).await?;
    sqlx::query(
        "INSERT INTO human_touches (workspace_id, kind, actor, at)
         VALUES ($1, 'e2e:audit', 'e2e-audit-actor', '2026-10-30T09:00:00Z')",
    )
    .bind(acme)
    .execute(pool)
    .await?;
    Ok(())
}
