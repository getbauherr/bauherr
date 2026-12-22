//! Pull requests in the Mirror: their checks, whether they merge cleanly, the checks of a deployment, and the
//! daily comparison with what is open on the forge.

use std::collections::{HashMap, HashSet};

use bauherr_core::intake::ItemKind;
use bauherr_core::lifecycle::deploy::{STAGING_DEPLOYMENT, STAGING_VERSION};
use bauherr_forge::{DeploymentState, ForgeRead, PullRequest};
use chrono::{DateTime, SubsecRound, Utc};
use sqlx::PgConnection;

use super::MirrorError;
use super::map::{CheckRow, check_row, item_from_issue, item_from_pull};
use super::store::{
    AwaitingMerge, ItemContext, KnownItem, clear_gone, gone_numbers, known_items, open_items,
    pulls_awaiting_checks, pulls_awaiting_deploy, pulls_awaiting_mergeability, save_mergeability,
    set_gone, upsert_checks, upsert_item,
};

/// Items stored per poll of issues, and per poll of pull requests.
pub const BATCH: usize = 50;
const PAGE: u32 = 50;
const RECONCILE_PAGE: u32 = 100;

/// Whether the Mirror already holds the item as the forge last changed it.
pub fn is_current(known: Option<&KnownItem>, updated_at: DateTime<Utc>) -> bool {
    known.is_some_and(|known| !known.gone && known.updated_at == Some(updated_at.trunc_subsecs(3)))
}

/// Stores the pull request and the checks of its head commit.
pub async fn store_pull(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    pull: &PullRequest,
) -> Result<(), MirrorError> {
    let item = upsert_item(&mut *conn, context, &item_from_pull(pull)).await?;
    if pull.head_sha.is_empty() {
        return Ok(());
    }
    let checks = forge.list_checks(&context.repo, &pull.head_sha).await?;
    let rows: Vec<CheckRow> = checks
        .iter()
        .map(|check| check_row(&pull.head_sha, check))
        .collect();
    upsert_checks(conn, context.workspace, item, &rows).await?;
    Ok(())
}

async fn staging_checks(
    repo: &str,
    forge: &dyn ForgeRead,
    sha: &str,
    fallback_url: &str,
) -> Result<Vec<CheckRow>, MirrorError> {
    let Some(deployment) = forge
        .latest_deployment(repo, "staging")
        .await?
        .filter(|deployment| deployment.sha == sha)
    else {
        return Ok(Vec::new());
    };
    let url = deployment.url.unwrap_or_else(|| fallback_url.to_owned());
    let row = |name: &str, status: &str, conclusion: Option<&str>| CheckRow {
        sha: sha.to_owned(),
        name: name.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        url: Some(url.clone()),
        forge_updated_at: None,
    };
    let deployed = match deployment.state {
        DeploymentState::Pending => row(STAGING_DEPLOYMENT, "in_progress", None),
        DeploymentState::Success => row(STAGING_DEPLOYMENT, "completed", Some("success")),
        DeploymentState::Failure => row(STAGING_DEPLOYMENT, "completed", Some("failure")),
    };
    if deployment.state != DeploymentState::Success {
        return Ok(vec![deployed]);
    }
    let version = if forge.commit_endpoint(repo, &url, sha).await? {
        row(STAGING_VERSION, "completed", Some("success"))
    } else {
        row(STAGING_VERSION, "in_progress", None)
    };
    Ok(vec![deployed, version])
}

/// Reads the checks of the merge commit of every Ticket that waits for its deployment, and with a staging
/// address the state of the staging deployment as two more checks; only pull request `number` when given.
pub async fn sync_deploy_checks(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    number: Option<i64>,
) -> Result<(), MirrorError> {
    for pull in pulls_awaiting_deploy(&mut *conn, context.source, number).await? {
        let checks = forge.list_checks(&context.repo, &pull.sha).await?;
        let mut rows: Vec<CheckRow> = checks
            .iter()
            .map(|check| check_row(&pull.sha, check))
            .collect();
        let url = pull.staging_url.as_deref().unwrap_or_default().trim();
        if !url.is_empty() {
            rows.extend(staging_checks(&context.repo, forge, &pull.sha, url).await?);
        }
        upsert_checks(&mut *conn, context.workspace, pull.item_id, &rows).await?;
        context.touch(pull.item_id);
    }
    Ok(())
}

fn merge_check_of(head_sha: &str, base_sha: &str) -> String {
    format!("{head_sha}@{base_sha}")
}

async fn read_mergeability(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    pull: &AwaitingMerge,
    base_sha: &str,
) -> Result<(), MirrorError> {
    let read = forge.get_pull_request(&context.repo, pull.number).await?;
    let check = read
        .mergeable
        .map(|_| merge_check_of(&read.head_sha, base_sha));
    let conflicts = read.mergeable == Some(false);
    let conflict_sha = conflicts.then_some(read.head_sha.as_str());
    save_mergeability(conn, pull.item_id, check.as_deref(), conflict_sha).await?;
    if conflicts {
        context.touch(pull.item_id);
    }
    Ok(())
}

/// Asks the forge whether the pull requests of Tickets at Verify and Ship merge cleanly: once per pair of
/// head and base commit, again while the forge has no answer.
pub async fn sync_mergeability(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
) -> Result<(), MirrorError> {
    let mut bases: HashMap<String, Option<String>> = HashMap::new();
    for pull in pulls_awaiting_mergeability(&mut *conn, context.source).await? {
        if !bases.contains_key(&pull.base_ref) {
            let branch = forge.get_branch(&context.repo, &pull.base_ref).await?;
            bases.insert(pull.base_ref.clone(), branch.map(|branch| branch.sha));
        }
        let Some(Some(base_sha)) = bases.get(&pull.base_ref) else {
            continue;
        };
        if pull.checked.as_deref() == Some(&merge_check_of(&pull.head_sha, base_sha)) {
            continue;
        }
        let base_sha = base_sha.clone();
        read_mergeability(conn, context, forge, &pull, &base_sha).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullsSynced {
    pub stored: usize,
    /// How many of the stored ones the Mirror did not hold as they are now.
    pub fresh: usize,
}

/// Stores the open pull requests that changed or whose checks a Ticket waits for, at most [`BATCH`] per call.
pub async fn sync_pulls(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    imported: bool,
) -> Result<PullsSynced, MirrorError> {
    let pending = pulls_awaiting_checks(&mut *conn, context.source).await?;
    let mut synced = PullsSynced {
        stored: 0,
        fresh: 0,
    };
    for page in 1.. {
        let pulls = forge
            .list_open_pull_requests(&context.repo, page, PAGE)
            .await?;
        let numbers: Vec<i64> = pulls.iter().map(|pull| pull.number).collect();
        let known = known_items(&mut *conn, context.source, &numbers).await?;
        let current = |pull: &PullRequest| is_current(known.get(&pull.number), pull.updated_at);
        let changed: Vec<&PullRequest> = pulls
            .iter()
            .filter(|pull| pending.contains(&pull.number) || !current(pull))
            .collect();
        for pull in changed.iter().take(BATCH - synced.stored) {
            store_pull(conn, context, forge, pull).await?;
            synced.stored += 1;
            if !current(pull) {
                synced.fresh += 1;
            }
        }
        if synced.stored >= BATCH || pulls.len() < PAGE as usize || (imported && changed.is_empty())
        {
            break;
        }
    }
    Ok(synced)
}

async fn open_on_forge(forge: &dyn ForgeRead, repo: &str) -> Result<HashSet<i64>, MirrorError> {
    let mut open: HashSet<i64> = forge
        .list_open_issues(repo)
        .await?
        .iter()
        .map(|issue| issue.number)
        .collect();
    for page in 1.. {
        let pulls = forge
            .list_open_pull_requests(repo, page, RECONCILE_PAGE)
            .await?;
        open.extend(pulls.iter().map(|pull| pull.number));
        if pulls.len() < RECONCILE_PAGE as usize {
            break;
        }
    }
    Ok(open)
}

async fn refresh(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
    kind: ItemKind,
    number: i64,
) -> Result<(), MirrorError> {
    if kind == ItemKind::Pr {
        let pull = forge.get_pull_request(&context.repo, number).await?;
        store_pull(conn, context, forge, &pull).await
    } else {
        let issue = forge.get_issue(&context.repo, number).await?;
        upsert_item(conn, context, &item_from_issue(&issue)).await?;
        Ok(())
    }
}

/// Compares the Mirror with what is open on the forge: an item marked gone that is open again is cleared,
/// an item the Mirror holds open that the forge no longer lists is read again, and marked gone when that read
/// fails.
pub async fn reconcile(
    conn: &mut PgConnection,
    context: &mut ItemContext,
    forge: &dyn ForgeRead,
) -> Result<(), MirrorError> {
    let open = open_on_forge(forge, &context.repo).await?;
    for number in gone_numbers(&mut *conn, context.source).await? {
        if open.contains(&number) {
            clear_gone(&mut *conn, context.source, number).await?;
        }
    }
    for item in open_items(&mut *conn, context.source).await? {
        if open.contains(&item.number) {
            continue;
        }
        match refresh(conn, context, forge, item.kind, item.number).await {
            Err(MirrorError::Forge(_)) => {
                set_gone(&mut *conn, context.source, item.number, context.now).await?;
            }
            other => other?,
        }
    }
    Ok(())
}
