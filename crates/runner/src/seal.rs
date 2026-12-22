//! What the Runner does with the checkout when the agent is done: push the change, read the facts.

use crate::clone::{GitError, Repo};
use crate::server::{Beat, Result, Sealed, Server, Work};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seal {
    /// `None` for stages that leave no facts behind.
    Done(Option<Sealed>),
    /// The run ends as failed with this reason; nothing more is written.
    Refused(String),
}

const BRANCH_MOVED: &str = "branch moved";
const NO_CHANGE: &str = "the agent left no change in the checkout";

async fn fresh_token(server: &dyn Server, work: &Work, repo: &mut Repo) -> Result<()> {
    let token = server.git_token(&work.lease).await?;
    repo.use_token(&token, &work.checkout.user);
    Ok(())
}

/// A heartbeat that fails when the lease is gone, so nothing is pushed for a run that no longer exists.
async fn hold_lease(server: &dyn Server, work: &Work) -> Result<()> {
    server.heartbeat(&work.lease, Beat::default()).await
}

async fn facts(repo: &Repo, base: &str, pushed: bool) -> Result<Sealed> {
    Ok(Sealed {
        head_sha: repo.git(&["rev-parse", "HEAD"]).await?,
        patch_id: repo.patch_id(base).await?,
        pushed,
    })
}

async fn push(server: &dyn Server, work: &Work, repo: &mut Repo, message: &str) -> Result<Seal> {
    let existing = work.checkout.from.is_some();
    fresh_token(server, work, repo).await?;
    hold_lease(server, work).await?;
    match repo.commit_and_push(message, existing).await {
        Ok(true) => {}
        Ok(false) => return Ok(Seal::Refused(NO_CHANGE.to_owned())),
        Err(GitError::Failed(said)) if existing && said.contains("stale info") => {
            return Ok(Seal::Refused(BRANCH_MOVED.to_owned()));
        }
        Err(error) => return Err(error.into()),
    }
    hold_lease(server, work).await?;
    let base = &work.checkout.default_branch;
    if existing {
        fresh_token(server, work, repo).await?;
        repo.fetch_base(base).await?;
    }
    Ok(Seal::Done(Some(facts(repo, base, true).await?)))
}

/// Pushes the change of a build run (`checkout.push` is the commit message) or reads the facts of a verify
/// run; other stages leave nothing.
pub async fn seal(server: &dyn Server, work: &Work, repo: &mut Repo) -> Result<Seal> {
    if let Some(message) = &work.checkout.push {
        return push(server, work, repo, message).await;
    }
    if work.stage != "verify" {
        return Ok(Seal::Done(None));
    }
    fresh_token(server, work, repo).await?;
    let base = &work.checkout.default_branch;
    repo.fetch_base(base).await?;
    Ok(Seal::Done(Some(facts(repo, base, false).await?)))
}
