use bauherr_core::readiness::{ReleaseFacts, highest_version, version_input_of};
use bauherr_forge::{ForgeError, ForgeRead};
use sqlx::PgExecutor;
use sqlx::types::Json;

use super::workflow::{Workflow, workflow_of};

fn is_workflow_file(path: &str) -> bool {
    path == ".gitlab-ci.yml"
        || path.strip_prefix(".github/workflows/").is_some_and(|name| {
            !name.contains('/')
                && (name
                    .strip_suffix(".yml")
                    .or_else(|| name.strip_suffix(".yaml")))
                .is_some_and(|stem| !stem.is_empty())
        })
}

async fn read_workflows(
    repo: &str,
    branch: &str,
    forge: &dyn ForgeRead,
) -> Result<Vec<Workflow>, ForgeError> {
    let listing = forge.list_files(repo, Some(branch)).await?;
    let mut workflows = Vec::new();
    for path in listing.paths.iter().filter(|path| is_workflow_file(path)) {
        let Ok(content) = forge.get_file(repo, path, Some(branch)).await else {
            continue;
        };
        if let Ok(workflow) = workflow_of(path, &content, branch) {
            workflows.push(workflow);
        }
    }
    Ok(workflows)
}

async fn last_version_of(repo: &str, forge: &dyn ForgeRead) -> Result<Option<String>, ForgeError> {
    let releases = forge.list_releases(repo).await?;
    let mut names = forge.list_tags(repo).await?;
    names.extend(releases.into_iter().map(|release| release.tag));
    Ok(highest_version(&names))
}

/// Reads the release setup of `repo`: the staging and production workflows, the staging address and whether
/// it answers with its commit, the highest version and the rights to write.
///
/// # Errors
///
/// Any error of the forge.
pub async fn read_release_facts(
    repo: &str,
    forge: &dyn ForgeRead,
) -> Result<ReleaseFacts, ForgeError> {
    let branch = forge.get_repository(repo).await?.default_branch;
    let workflows = read_workflows(repo, &branch, forge).await?;
    let staging = workflows
        .iter()
        .find(|workflow| workflow.staging_on_default);
    let production = workflows.iter().find(|workflow| {
        workflow
            .environments
            .iter()
            .any(|name| name == "production")
    });
    let deployment = forge.latest_deployment(repo, "staging").await?;
    let address = deployment.as_ref().and_then(|found| found.url.clone());
    let commit_endpoint = match (&deployment, &address) {
        (Some(found), Some(url)) if !url.is_empty() => {
            Some(forge.commit_endpoint(repo, url, &found.sha).await?)
        }
        _ => None,
    };
    let last_version = last_version_of(repo, forge).await?;
    Ok(ReleaseFacts {
        staging_workflow: staging.map(|workflow| workflow.path.clone()),
        production_workflow: production.map(|workflow| workflow.path.clone()),
        version_input: production.and_then(|workflow| version_input_of(&workflow.inputs)),
        staging_address: address,
        commit_endpoint,
        last_version,
        can_write: forge.can_write(repo).await?,
    })
}

/// Reads the release facts and stores them on the ticket source.
///
/// # Errors
///
/// An error of the forge, or of the database.
pub async fn refresh_release_facts(
    db: impl PgExecutor<'_>,
    source: i64,
    repo: &str,
    forge: &dyn ForgeRead,
) -> Result<(), RefreshError> {
    let facts = read_release_facts(repo, forge).await?;
    sqlx::query("UPDATE ticket_sources SET release_facts = $2, updated_at = now() WHERE id = $1")
        .bind(source)
        .bind(Json(&facts))
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    #[error(transparent)]
    Forge(#[from] ForgeError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}
