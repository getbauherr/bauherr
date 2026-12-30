use async_trait::async_trait;
use bauherr_core::readiness::{releases_only, sort_versions};
use bauherr_core::views::iso::iso;
use bauherr_forge::{Check, ForgeError, ForgeRead, Release};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use sqlx::{PgExecutor, PgPool};
use ts_rs::TS;

use crate::mirror::BoxError;
use crate::mirror::sources::SourceRow;
use crate::readiness::ReleaseStateRefresh;
use crate::readiness::release_facts::RefreshError;

/// How many versions the stored state lists, newest first.
pub const MAX_VERSIONS: usize = 20;
/// The notes of a forge release are kept up to this many characters.
pub const NOTES_MAX: usize = 20_000;
const PASSED: [&str; 3] = ["success", "neutral", "skipped"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ReleaseChecks")]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    Passing,
    Failing,
    Running,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Production {
    pub sha: String,
    /// The version whose tag points at the deployed commit.
    pub tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Staging {
    pub sha: String,
    pub checks: Checks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub tag: String,
    pub at: Option<String>,
    pub notes: String,
    pub url: Option<String>,
}

/// What the forge said about releases and deployments when the repository was last read; stored on the
/// ticket source, read by every release view without a forge call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseState {
    pub production: Option<Production>,
    pub staging: Option<Staging>,
    pub versions: Vec<Version>,
    /// When the newest version that is no longer listed was made: where the oldest listed one starts.
    #[serde(default)]
    pub older_at: Option<String>,
}

pub fn checks_of(checks: &[Check]) -> Checks {
    if checks.is_empty() {
        return Checks::None;
    }
    if checks.iter().any(|check| check.status != "completed") {
        return Checks::Running;
    }
    let passed = |check: &Check| PASSED.contains(&check.conclusion.as_deref().unwrap_or(""));
    if checks.iter().all(passed) {
        Checks::Passing
    } else {
        Checks::Failing
    }
}

struct Stamped<'a> {
    release: Option<&'a Release>,
    sha: Option<String>,
    at: Option<String>,
}

async fn stamp_of_tag<'a>(
    repo: &str,
    forge: &dyn ForgeRead,
    releases: &'a [Release],
    tag: &str,
) -> Result<Stamped<'a>, ForgeError> {
    let release = releases.iter().find(|entry| entry.tag == tag);
    let sha = match release {
        Some(release) => Some(release.sha.clone()),
        None => forge.tag_sha(repo, tag).await?,
    };
    let at = match (release.and_then(|found| found.created_at), &sha) {
        (Some(at), _) => Some(at),
        (None, Some(sha)) if !sha.is_empty() => Some(forge.get_commit_date(repo, sha).await?),
        (None, _) => None,
    };
    Ok(Stamped {
        release,
        sha,
        at: at.as_ref().map(iso),
    })
}

/// Reads the releases, tags and deployments of `repo`.
///
/// # Errors
///
/// Any error of the forge.
pub async fn read_release_state(
    repo: &str,
    forge: &dyn ForgeRead,
) -> Result<ReleaseState, ForgeError> {
    let releases = forge.list_releases(repo).await?;
    let mut tags: Vec<String> = Vec::new();
    let listed = forge.list_tags(repo).await?;
    for tag in listed
        .into_iter()
        .chain(releases.iter().map(|release| release.tag.clone()))
    {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let sorted = sort_versions(&releases_only(&tags));
    let mut found: Vec<(Version, Option<String>)> = Vec::new();
    for tag in sorted.iter().take(MAX_VERSIONS) {
        let stamped = stamp_of_tag(repo, forge, &releases, tag).await?;
        let version = Version {
            tag: tag.clone(),
            at: stamped.at,
            notes: stamped
                .release
                .map(|release| release.body.chars().take(NOTES_MAX).collect())
                .unwrap_or_default(),
            url: stamped.release.map(|release| release.url.clone()),
        };
        found.push((version, stamped.sha));
    }
    let older_at = match sorted.get(MAX_VERSIONS) {
        Some(older) => stamp_of_tag(repo, forge, &releases, older).await?.at,
        None => None,
    };
    let production = forge.latest_deployment(repo, "production").await?;
    let staging = match forge.latest_deployment(repo, "staging").await? {
        Some(staging) => Some(Staging {
            checks: checks_of(&forge.list_checks(repo, &staging.sha).await?),
            sha: staging.sha,
        }),
        None => None,
    };
    Ok(ReleaseState {
        production: production.map(|deployed| Production {
            tag: found
                .iter()
                .find(|(_, sha)| sha.as_deref() == Some(deployed.sha.as_str()))
                .map(|(version, _)| version.tag.clone()),
            sha: deployed.sha,
        }),
        staging,
        versions: found.into_iter().map(|(version, _)| version).collect(),
        older_at,
    })
}

/// Reads the release state and stores it on the ticket source.
///
/// # Errors
///
/// An error of the forge, or of the database.
pub async fn refresh_release_state(
    db: impl PgExecutor<'_>,
    source: i64,
    repo: &str,
    forge: &dyn ForgeRead,
) -> Result<(), RefreshError> {
    let state = read_release_state(repo, forge).await?;
    sqlx::query("UPDATE ticket_sources SET release_state = $2, updated_at = now() WHERE id = $1")
        .bind(source)
        .bind(Json(&state))
        .execute(db)
        .await?;
    Ok(())
}

/// The release state step of the daily readiness check.
pub struct ReleaseStates(pub PgPool);

#[async_trait]
impl ReleaseStateRefresh for ReleaseStates {
    async fn refresh_release_state(
        &self,
        source: &SourceRow,
        forge: &dyn ForgeRead,
    ) -> Result<(), BoxError> {
        Ok(refresh_release_state(&self.0, source.id, &source.repo, forge).await?)
    }
}
