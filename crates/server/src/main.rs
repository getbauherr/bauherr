use std::future::Future;
use std::io::Read;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use bauherr_runner::guards::{self, Policy};
use bauherr_server::api::{self, health};
use bauherr_server::cli;
use bauherr_server::config::{self, Config, DatabaseConfig, Secret};
use bauherr_server::db;
use bauherr_server::import;
use bauherr_server::jobs::{Handlers, Worker};
use bauherr_server::state::AppState;
use clap::{Parser, Subcommand};
use sqlx::{Connection, PgConnection};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "bauherr", version, about = "The Bauherr software factory")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The HTTP API, the MCP endpoint and the web UI.
    Serve(Box<Config>),
    /// The scheduler, background jobs and the Runner pool.
    Worker(Box<Config>),
    /// Brings the database schema up to date.
    Migrate(DatabaseConfig),
    /// Copies an old Payload database into the new schema.
    Import {
        /// `DATABASE_URL` of the old database.
        #[arg(long, hide_env_values = true)]
        from: Secret,
        /// Seals secrets the old database holds unencrypted.
        #[arg(long, env = "ENCRYPTION_KEY", hide_env_values = true)]
        encryption_key: Option<Secret>,
        /// A file that holds the encryption key; it wins over `--encryption-key`.
        #[arg(long, env = "ENCRYPTION_KEY_FILE")]
        encryption_key_file: Option<PathBuf>,
        #[command(flatten)]
        database: DatabaseConfig,
    },
    /// Fills the database with fixtures.
    #[cfg(feature = "fake-forge")]
    Seed {
        /// Which fixtures, for example `e2e`.
        name: String,
        #[command(flatten)]
        database: DatabaseConfig,
    },
    /// Exits 0 when the server on this machine answers healthy.
    Healthcheck {
        #[arg(long, env = "PORT", default_value_t = 3000)]
        port: u16,
    },
    /// Hooks the claude CLI calls during a run.
    Hook {
        #[command(subcommand)]
        hook: Hook,
    },
    /// Installs Bauherr into a folder and starts it.
    Init(cli::InstallArgs),
    /// Starts an installed Bauherr.
    Up(cli::InstallArgs),
    /// Stops an installed Bauherr.
    Down(cli::DownArgs),
    /// Shows the containers of an installed Bauherr.
    Status(cli::DirArgs),
    /// Moves an installed Bauherr to this version.
    Upgrade(cli::DirArgs),
    /// Works on a pack of skills and rules.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
}

#[derive(Subcommand)]
enum Hook {
    /// Decides whether the agent may make the tool call read from stdin.
    PreToolUse {
        /// What the run may do, as JSON: `cwd`, `owned`, `gateway_host`.
        #[arg(long, value_parser = policy)]
        policy: Policy,
    },
}

fn policy(json: &str) -> Result<Policy, serde_json::Error> {
    serde_json::from_str(json)
}

#[derive(Subcommand)]
enum PackCommand {
    /// Checks a pack folder.
    Lint(cli::PackArgs),
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Migrate(database) => {
            let pool = db::connect(&database)
                .await
                .context("cannot connect to the database")?;
            db::migrate(&pool)
                .await
                .context("the schema could not be brought up to date")?;
            println!("The database schema is up to date.");
            Ok(())
        }
        Command::Healthcheck { port } => {
            if health::probe(port).context("the server does not answer")? {
                Ok(())
            } else {
                bail!("the server is not healthy")
            }
        }
        Command::Serve(config) => serve(config.normalized()).await,
        Command::Worker(config) => work(config.normalized()).await,
        Command::Import {
            from,
            encryption_key,
            encryption_key_file,
            database,
        } => {
            let key = config::read_secret(
                "ENCRYPTION_KEY",
                encryption_key.as_ref(),
                encryption_key_file.as_deref(),
            )?;
            let pool = db::connect(&database)
                .await
                .context("cannot connect to the database")?;
            let mut old = PgConnection::connect(from.expose())
                .await
                .context("cannot connect to the old database")?;
            let report = import::run(&mut old, &pool, key.as_ref()).await?;
            println!("{report}");
            Ok(())
        }
        #[cfg(feature = "fake-forge")]
        Command::Seed { .. } => not_implemented("seed"),
        Command::Hook {
            hook: Hook::PreToolUse { policy },
        } => {
            let mut input = String::new();
            if std::io::stdin().read_to_string(&mut input).is_err() {
                input.clear();
            }
            println!("{}", guards::pre_tool_use(&input, &policy));
            Ok(())
        }
        Command::Init(args) => cli::finish(cli::init(&args)),
        Command::Up(args) => cli::finish(cli::up(&args)),
        Command::Down(args) => cli::finish(cli::down(&args)),
        Command::Status(args) => cli::finish(cli::status(&args)),
        Command::Upgrade(args) => cli::finish(cli::upgrade(&args)),
        Command::Pack {
            command: PackCommand::Lint(args),
        } => cli::finish(cli::pack_lint(&args)),
    }
}

#[cfg(feature = "fake-forge")]
fn not_implemented(command: &str) -> anyhow::Result<()> {
    bail!("bauherr {command} is not implemented")
}

async fn start(config: Config) -> anyhow::Result<AppState> {
    let level = EnvFilter::try_new(&config.log_level).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(level)
        .init();
    let pool = db::connect(&config.database)
        .await
        .context("cannot connect to the database")?;
    AppState::live(config, pool)
}

fn stop_signal() -> anyhow::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

async fn serve(config: Config) -> anyhow::Result<()> {
    let stop = stop_signal()?;
    let state = start(config).await?;
    if state.config.trusted_proxy_hops == 0 {
        tracing::warn!(
            "TRUSTED_PROXY_HOPS=0: x-forwarded-for is ignored, \
             so the per-IP sign-in limit is off (the per-account cap still applies)"
        );
    }
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, state.config.port))
        .await
        .with_context(|| format!("cannot listen on port {}", state.config.port))?;
    tracing::info!(
        port = listener.local_addr()?.port(),
        "bauherr serve is listening"
    );
    axum::serve(listener, api::router(state))
        .with_graceful_shutdown(stop)
        .await?;
    Ok(())
}

async fn work(config: Config) -> anyhow::Result<()> {
    let stop = stop_signal()?;
    let state = start(config).await?;
    let handlers = Handlers::standard();
    let open = handlers.open();
    if !open.is_empty() {
        tracing::warn!(?open, "schedules and job kinds without a handler");
    }
    let worker = Arc::new(Worker::new(state.clone(), handlers));
    let running = tokio::spawn({
        let worker = worker.clone();
        async move { worker.run().await }
    });
    let parts: Option<bauherr_server::runs::runner::Parts> = None;
    let runs = parts
        .map(|parts| bauherr_server::runs::runner::start(&state, parts))
        .transpose()
        .context("the Runner pool did not start")?;
    if runs.is_none() {
        tracing::warn!(
            "the Runner pool is not started: \
             the engine, the Mirror store and the run tools are not wired into the worker"
        );
    }
    tracing::info!("bauherr worker is running");
    stop.await;
    worker.stop();
    if let Some(runs) = runs {
        runs.stop().await;
    }
    running.await?;
    Ok(())
}
