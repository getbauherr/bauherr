//! The pull request, deploy and staging parts of the ticket page.

use bauherr_core::events::{AppEvent, Stage};
use bauherr_core::lifecycle::deploy::{STAGING_DEPLOYMENT, STAGING_VERSION, commit_checks_url};
use bauherr_core::views::iso::iso;
use bauherr_core::views::stages::stage_entry;
use serde::Serialize;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use super::rows::Adopted;
use super::ticket_parts::{
    CheckView, OtherPull, load_checks, load_item, load_other_pulls, pull_number_of,
};
use crate::store::events::StoredEvent;
use crate::store::records::StoredRecord;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullView {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub state: String,
    pub head_sha: String,
    pub author: String,
    pub checks: Vec<CheckView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct StagingView {
    pub since: String,
    pub sha: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DeployView {
    #[ts(type = "\"failed\" | \"overdue\"")]
    pub reason: bauherr_core::events::StallReason,
    pub checks: Vec<String>,
    pub url: String,
}

/// What the ticket knows of its pull requests.
pub struct Pulls {
    pub pull_request: Option<PullView>,
    pub adopted: Option<Adopted>,
    pub other_pulls: Vec<OtherPull>,
}

async fn pull_of(
    db: &mut PgConnection,
    workspace: i64,
    repo: &str,
    number: Option<i64>,
) -> sqlx::Result<Option<PullView>> {
    let Some(number) = number else {
        return Ok(None);
    };
    let Some(item) = load_item(&mut *db, workspace, repo, number).await? else {
        return Ok(None);
    };
    let checks = load_checks(db, &item).await?;
    Ok(Some(PullView {
        number,
        title: item.title,
        url: item.url,
        state: item.state,
        head_sha: item.head_sha,
        author: item.author,
        checks,
    }))
}

pub async fn pulls_of(
    db: &mut PgConnection,
    stored: &StoredRecord,
    events: &[StoredEvent],
) -> sqlx::Result<Pulls> {
    let source = &stored.record.source;
    let pr = pull_number_of(stored, events);
    let pull_request = pull_of(db, stored.workspace, &source.repo, pr).await?;
    let adopted = source.adopted.as_ref().map(|adopted| Adopted {
        pr: adopted.pr,
        author: pull_request
            .as_ref()
            .map(|pull| pull.author.clone())
            .unwrap_or_default(),
    });
    let other_pulls =
        load_other_pulls(db, stored.workspace, &source.repo, source.number, pr).await?;
    Ok(Pulls {
        pull_request,
        adopted,
        other_pulls,
    })
}

pub fn deploy_of(
    stored: &StoredRecord,
    events: &[StoredEvent],
    pull: Option<&PullView>,
) -> Option<DeployView> {
    let stalled = events.iter().rev().find_map(|stored| match &stored.event {
        AppEvent::ShipDeployStalled { reason, checks } => Some((*reason, checks.clone())),
        _ => None,
    });
    let merged = events.iter().rev().find_map(|stored| match &stored.event {
        AppEvent::ShipMerged { sha } => Some(sha.as_str()),
        _ => None,
    });
    if stored.card.as_ref().map(|card| card.shown.reason.as_str()) != Some("deploy-stalled") {
        return None;
    }
    let ((reason, checks), sha, pull) = (stalled?, merged?, pull?);
    Some(DeployView {
        reason,
        checks,
        url: commit_checks_url(stored.record.source.forge.as_str(), &pull.url, sha),
    })
}

#[derive(FromRow)]
struct CheckRow {
    name: String,
    conclusion: Option<String>,
    url: Option<String>,
}

/// The staging address once both staging checks of the merge commit passed.
async fn staging_confirmed(
    db: &mut PgConnection,
    item: i64,
    sha: &str,
) -> sqlx::Result<Option<Option<String>>> {
    let rows: Vec<CheckRow> = sqlx::query_as(
        "SELECT name, conclusion, url FROM mirror_checks WHERE item_id = $1 AND sha = $2 AND name IN ($3, $4)",
    )
    .bind(item)
    .bind(sha)
    .bind(STAGING_DEPLOYMENT)
    .bind(STAGING_VERSION)
    .fetch_all(db)
    .await?;
    let passed = |name: &str| {
        rows.iter()
            .find(|row| row.name == name && row.conclusion.as_deref() == Some("success"))
    };
    let (Some(deployment), Some(_)) = (passed(STAGING_DEPLOYMENT), passed(STAGING_VERSION)) else {
        return Ok(None);
    };
    Ok(Some(deployment.url.clone().filter(|url| {
        url.starts_with("http://") || url.starts_with("https://")
    })))
}

/// Staging after the last merge and a later deploy; unconfirmed when the checks do not both pass.
pub async fn staging_of(
    db: &mut PgConnection,
    stored: &StoredRecord,
    events: &[StoredEvent],
    pull: Option<&PullView>,
) -> sqlx::Result<(Option<StagingView>, bool)> {
    let Some(merged) = events
        .iter()
        .rposition(|stored| matches!(stored.event, AppEvent::ShipMerged { .. }))
    else {
        return Ok((None, false));
    };
    let AppEvent::ShipMerged { sha } = &events[merged].event else {
        return Ok((None, false));
    };
    let deployed = events[merged + 1..]
        .iter()
        .rfind(|stored| matches!(stored.event, AppEvent::ShipDeployed {}));
    let (Some(deployed), Some(pull)) = (deployed, pull) else {
        return Ok((None, false));
    };
    let item = load_item(
        &mut *db,
        stored.workspace,
        &stored.record.source.repo,
        pull.number,
    )
    .await?;
    let confirmed = match item {
        Some(item) => staging_confirmed(db, item.id, sha).await?,
        None => None,
    };
    Ok(match confirmed {
        Some(url) => (
            Some(StagingView {
                since: iso(&deployed.created_at),
                sha: sha.clone(),
                url,
            }),
            false,
        ),
        None => (None, true),
    })
}

/// When the last build entered verify.
pub fn verify_since_of(events: &[StoredEvent]) -> Option<String> {
    events
        .iter()
        .rfind(|stored| stage_entry(stored.event.kind()) == Some(Stage::Verify))
        .map(|stored| iso(&stored.created_at))
}
