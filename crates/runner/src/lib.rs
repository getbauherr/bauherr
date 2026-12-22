//! The headless executor of Bauherr runs: a hardened clone, a `claude` child with guards and a gateway key
//! proxy, and the seal that pushes the result. It talks to the server only through [`Server`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub mod claude;
pub mod clone;
pub mod group;
pub mod guards;
pub mod pool;
pub mod proofs;
pub mod proxy;
pub mod seal;
pub mod server;
pub mod uid_pool;
pub mod work;
pub mod workdir;

#[cfg(test)]
mod testing;

pub use server::*;
pub use work::{Ended, work_run};

use pool::Pool;
use uid_pool::UidPool;

/// Time between two heartbeats of a run that is busy.
pub const BEAT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct RunnerConfig {
    /// The pinned `claude` binary.
    pub claude_bin: PathBuf,
    /// The binary whose `hook pre-tool-use` subcommand guards the agent's tools.
    pub hook_exe: PathBuf,
    /// Base address of the LLM gateway; without it every run fails.
    pub gateway_url: Option<String>,
    /// Time allowed for one turn of the agent.
    pub turn_timeout: Duration,
    pub beat: Duration,
    pub uids: Arc<UidPool>,
    /// Where the private roots of the runs' checkouts are created.
    pub checkout_parent: PathBuf,
}

impl RunnerConfig {
    #[must_use]
    pub fn new(claude_bin: PathBuf, hook_exe: PathBuf, gateway_url: Option<String>) -> Self {
        Self {
            claude_bin,
            hook_exe,
            gateway_url,
            turn_timeout: claude::TIMEOUT,
            beat: BEAT,
            uids: Arc::new(UidPool::detect()),
            checkout_parent: std::env::temp_dir(),
        }
    }
}

/// Claims the next waiting run and works it; `None` when nothing waits.
pub async fn run_once(server: &dyn Server, config: &RunnerConfig) -> Result<Option<Ended>> {
    match server.claim().await? {
        Some(work) => Ok(Some(work_run(server, config, work).await)),
        None => Ok(None),
    }
}

/// Keeps `max` calls of [`run_once`] going, topped up every `interval`.
pub fn start_pool(
    server: Arc<dyn Server>,
    config: Arc<RunnerConfig>,
    max: usize,
    interval: Duration,
) -> Pool {
    Pool::start(max, interval, move || {
        let (server, config) = (Arc::clone(&server), Arc::clone(&config));
        async move {
            if let Err(error) = run_once(server.as_ref(), &config).await {
                tracing::error!(%error, "run-agent failed");
            }
        }
    })
}
