use bauherr_forge::{BranchMerge, Forge};

use super::{Result, WriteError};

/// What bringing a pull request up to date with its base did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchUpdate {
    /// The branch already held the base.
    Current { head_sha: String },
    /// The base was merged in: the branch has a new head.
    Updated { head_sha: String },
    /// The base does not merge into the branch.
    Conflict { base: String },
}

pub(super) async fn bring_up_to_date(
    forge: &dyn Forge,
    repo: &str,
    number: i64,
    retarget: bool,
) -> Result<BranchUpdate> {
    let pull = forge.get_pull_request(repo, number).await?;
    let base = if retarget {
        forge.get_repository(repo).await?.default_branch
    } else {
        pull.base.clone()
    };
    if pull.base != base {
        forge.retarget_pull_request(repo, number, &base).await?;
    }
    let Some(branch) = forge.get_branch(repo, &base).await? else {
        return Err(WriteError::TargetNotFound(format!(
            "{repo} has no branch {base}."
        )));
    };
    Ok(
        match forge
            .merge_into_branch(repo, &pull.head, &branch.sha)
            .await?
        {
            BranchMerge::Conflict => BranchUpdate::Conflict { base },
            BranchMerge::Merged { sha } if sha == pull.head_sha => {
                BranchUpdate::Current { head_sha: sha }
            }
            BranchMerge::Merged { sha } => BranchUpdate::Updated { head_sha: sha },
        },
    )
}
