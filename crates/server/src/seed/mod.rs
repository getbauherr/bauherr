//! `bauherr seed`: the first Admin of an installation and, with `fake-forge`, the e2e fixtures and
//! the fake forge and models they stand on.

mod admin;
#[cfg(feature = "fake-forge")]
mod board;
#[cfg(feature = "fake-forge")]
mod bulk;
#[cfg(feature = "fake-forge")]
mod db;
#[cfg(feature = "fake-forge")]
mod engine;
#[cfg(feature = "fake-forge")]
pub mod fake;
#[cfg(feature = "fake-forge")]
mod features;
#[cfg(feature = "fake-forge")]
mod fixtures;
#[cfg(feature = "fake-forge")]
mod history;
#[cfg(feature = "fake-forge")]
mod llm;
#[cfg(feature = "fake-forge")]
mod png;
#[cfg(feature = "fake-forge")]
mod scenario;
#[cfg(feature = "fake-forge")]
mod tickets;
#[cfg(feature = "fake-forge")]
mod workspaces;

use clap::{Args, Subcommand};

pub use self::admin::{AdminArgs, FirstAdmin, first_admin};
#[cfg(feature = "fake-forge")]
pub use self::fixtures::{FixtureArgs, Login, bulk, e2e};
#[cfg(feature = "fake-forge")]
pub use self::llm::{FakeLlm, FakeRetroModel};
use crate::cli;

/// Without a variant: seeds the installation in `--dir`, as the npm CLI's `seed` did.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct SeedArgs {
    #[command(subcommand)]
    what: Option<What>,
    #[command(flatten)]
    install: cli::SeedInstallArgs,
}

#[derive(Debug, Subcommand)]
enum What {
    /// The Admin and the first Workspace, written from inside the installation.
    Admin(Box<AdminArgs>),
    /// Everything the end-to-end tests stand on.
    #[cfg(feature = "fake-forge")]
    E2e(FixtureArgs),
    /// The large Product alone.
    #[cfg(feature = "fake-forge")]
    Bulk(FixtureArgs),
}

/// The `seed` subcommand.
pub async fn run(args: SeedArgs) -> anyhow::Result<()> {
    match args.what {
        None => cli::finish(cli::seed(&args.install)),
        Some(What::Admin(args)) => admin::run(*args).await,
        #[cfg(feature = "fake-forge")]
        Some(What::E2e(args)) => fixtures::run("e2e", args).await,
        #[cfg(feature = "fake-forge")]
        Some(What::Bulk(args)) => fixtures::run("bulk", args).await,
    }
}
