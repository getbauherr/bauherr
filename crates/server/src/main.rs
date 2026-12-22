use anyhow::{Context, bail};
use bauherr_server::api::health;
use bauherr_server::config::{Config, DatabaseConfig, Secret};
use bauherr_server::db;
use clap::{Parser, Subcommand};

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
    Init,
    /// Starts an installed Bauherr.
    Up,
    /// Stops an installed Bauherr.
    Down,
    /// Shows the containers of an installed Bauherr.
    Status,
    /// Moves an installed Bauherr to this version.
    Upgrade,
    /// Works on a pack of skills and rules.
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
}

#[derive(Subcommand)]
enum Hook {
    /// Decides whether the agent may make the tool call read from stdin.
    PreToolUse,
}

#[derive(Subcommand)]
enum PackCommand {
    /// Checks a pack folder.
    Lint,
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
        Command::Serve(_) => not_implemented("serve"),
        Command::Worker(_) => not_implemented("worker"),
        Command::Import { .. } => not_implemented("import"),
        #[cfg(feature = "fake-forge")]
        Command::Seed { .. } => not_implemented("seed"),
        Command::Hook { .. } => not_implemented("hook"),
        Command::Init => not_implemented("init"),
        Command::Up => not_implemented("up"),
        Command::Down => not_implemented("down"),
        Command::Status => not_implemented("status"),
        Command::Upgrade => not_implemented("upgrade"),
        Command::Pack { .. } => not_implemented("pack"),
    }
}

fn not_implemented(command: &str) -> anyhow::Result<()> {
    bail!("bauherr {command} is not implemented")
}
