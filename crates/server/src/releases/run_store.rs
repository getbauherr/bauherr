//! The rows of `product_releases`: one per release run.

use bauherr_core::releases::ready::DoneRun;
use bauherr_core::releases::run_steps::{ReleaseRun, RunState, Step, TicketRef, new_steps};
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor, PgPool};

use super::notes_store::UNRELEASED;
use super::{ProductAt, ReleaseError};
use crate::db;

/// How long a run stays claimed by the worker that advances it.
pub const LEASE_MINUTES: i64 = 2;

#[derive(FromRow)]
struct Row {
    id: i64,
    workspace_id: i64,
    product_id: i64,
    version: String,
    sha: String,
    state: String,
    steps: Json<Vec<Step>>,
    body: Option<String>,
    tickets: Json<Vec<TicketRef>>,
    forge_release: Option<String>,
    failure: Option<String>,
}

impl TryFrom<Row> for ReleaseRun {
    type Error = sqlx::Error;

    fn try_from(row: Row) -> sqlx::Result<Self> {
        let state = RunState::from_word(&row.state).ok_or_else(|| {
            sqlx::Error::Decode(format!("unknown run state {}", row.state).into())
        })?;
        Ok(Self {
            id: row.id,
            workspace: row.workspace_id,
            product: row.product_id,
            version: row.version,
            sha: row.sha,
            state,
            steps: row.steps.0,
            body: row.body.unwrap_or_default(),
            tickets: row.tickets.0,
            forge_release: row.forge_release,
            failure: row.failure,
        })
    }
}

fn run_of(row: Option<Row>) -> sqlx::Result<Option<ReleaseRun>> {
    row.map(ReleaseRun::try_from).transpose()
}

pub async fn read_run(db: impl PgExecutor<'_>, id: i64) -> sqlx::Result<Option<ReleaseRun>> {
    let row = sqlx::query_as(
        "SELECT id, workspace_id, product_id, version, sha, state, steps, body, tickets, forge_release, failure \
         FROM product_releases WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    run_of(row)
}

/// The run when it belongs to the Product in its Workspace.
pub async fn read_run_in(
    db: impl PgExecutor<'_>,
    id: i64,
    at: ProductAt,
) -> sqlx::Result<Option<ReleaseRun>> {
    let row = sqlx::query_as(
        "SELECT id, workspace_id, product_id, version, sha, state, steps, body, tickets, forge_release, failure \
         FROM product_releases WHERE id = $1 AND workspace_id = $2 AND product_id = $3",
    )
    .bind(id)
    .bind(at.workspace)
    .bind(at.product)
    .fetch_optional(db)
    .await?;
    run_of(row)
}

pub async fn done_runs(db: impl PgExecutor<'_>, product: i64) -> sqlx::Result<Vec<DoneRun>> {
    let rows: Vec<(String, Json<Vec<TicketRef>>)> = sqlx::query_as(
        "SELECT version, tickets FROM product_releases WHERE product_id = $1 AND state = 'done'",
    )
    .bind(product)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(version, tickets)| DoneRun {
            version,
            tickets: tickets.0,
        })
        .collect())
}

/// The version of every run of the Product, whatever became of it.
pub async fn used_versions(db: impl PgExecutor<'_>, product: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT version FROM product_releases WHERE product_id = $1")
        .bind(product)
        .fetch_all(db)
        .await
}

/// The versions of the runs that are not done and have not published their notes.
pub async fn unfinished_versions(
    db: impl PgExecutor<'_>,
    product: i64,
) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT version FROM product_releases WHERE product_id = $1 AND state <> 'done' \
           AND NOT EXISTS ( \
             SELECT 1 FROM jsonb_array_elements(steps) AS s WHERE s->>'id' = 'publish' AND s->>'status' = 'done')",
    )
    .bind(product)
    .fetch_all(db)
    .await
}

/// The run of the Product that is running or has failed.
pub async fn open_run(db: impl PgExecutor<'_>, product: i64) -> sqlx::Result<Option<ReleaseRun>> {
    let row = sqlx::query_as(
        "SELECT id, workspace_id, product_id, version, sha, state, steps, body, tickets, forge_release, failure \
         FROM product_releases WHERE product_id = $1 AND state IN ('running', 'failed') ORDER BY id DESC LIMIT 1",
    )
    .bind(product)
    .fetch_optional(db)
    .await?;
    run_of(row)
}

pub async fn run_by_version(
    db: impl PgExecutor<'_>,
    product: i64,
    version: &str,
) -> sqlx::Result<Option<ReleaseRun>> {
    let row = sqlx::query_as(
        "SELECT id, workspace_id, product_id, version, sha, state, steps, body, tickets, forge_release, failure \
         FROM product_releases WHERE product_id = $1 AND version = $2",
    )
    .bind(product)
    .bind(version)
    .fetch_optional(db)
    .await?;
    run_of(row)
}

pub async fn running_ids(db: impl PgExecutor<'_>) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar("SELECT id FROM product_releases WHERE state = 'running' ORDER BY id")
        .fetch_all(db)
        .await
}

pub struct NewRun<'a> {
    pub at: ProductAt,
    pub version: &'a str,
    pub sha: &'a str,
    pub body: &'a str,
    pub tickets: &'a [TicketRef],
}

/// Creates the run and copies the unreleased notes to its version, while no other transaction creates a run
/// of the Product.
///
/// # Errors
///
/// `Refused` when a run of the Product is running or has failed.
pub async fn create_run(pool: &PgPool, new: &NewRun<'_>) -> Result<ReleaseRun, ReleaseError> {
    db::transaction(pool, async |conn: &mut PgConnection| {
        sqlx::query("SELECT id FROM products WHERE id = $1 FOR UPDATE")
            .bind(new.at.product)
            .execute(&mut *conn)
            .await?;
        let open: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM product_releases WHERE product_id = $1 AND state IN ('running', 'failed') LIMIT 1",
        )
        .bind(new.at.product)
        .fetch_optional(&mut *conn)
        .await?;
        if open.is_some() {
            return Err(ReleaseError::Refused(
                "Another release of this product is not finished yet.".to_owned(),
            ));
        }
        let row: Row = sqlx::query_as(
            "INSERT INTO product_releases (workspace_id, product_id, version, sha, state, steps, body, tickets) \
             VALUES ($1, $2, $3, $4, 'running', $5, $6, $7) \
             RETURNING id, workspace_id, product_id, version, sha, state, steps, body, tickets, forge_release, \
               failure",
        )
        .bind(new.at.workspace)
        .bind(new.at.product)
        .bind(new.version)
        .bind(new.sha)
        .bind(Json(new_steps()))
        .bind(new.body)
        .bind(Json(new.tickets))
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query(
            "INSERT INTO release_notes (workspace_id, product_id, version, items, internal_count, generated_at) \
             SELECT workspace_id, product_id, $2, items, internal_count, generated_at \
             FROM release_notes WHERE product_id = $1 AND version = $3 \
             ON CONFLICT (product_id, version) DO NOTHING",
        )
        .bind(new.at.product)
        .bind(new.version)
        .bind(UNRELEASED)
        .execute(&mut *conn)
        .await?;
        Ok(ReleaseRun::try_from(row)?)
    })
    .await
}

/// Takes the running run for one worker; `false` when another worker holds it and its lease has not run out.
pub async fn claim(db: impl PgExecutor<'_>, id: i64, now: DateTime<Utc>) -> sqlx::Result<bool> {
    let claimed: Option<i64> = sqlx::query_scalar(
        "UPDATE product_releases SET claimed_at = $2 \
         WHERE id = $1 AND state = 'running' AND (claimed_at IS NULL OR claimed_at < $3) RETURNING id",
    )
    .bind(id)
    .bind(now)
    .bind(now - TimeDelta::minutes(LEASE_MINUTES))
    .fetch_optional(db)
    .await?;
    Ok(claimed.is_some())
}

pub async fn unclaim(db: impl PgExecutor<'_>, id: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE product_releases SET claimed_at = NULL WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub struct RunChange<'a> {
    pub steps: &'a [Step],
    pub state: RunState,
    pub failure: Option<&'a str>,
    pub forge_release: Option<&'a str>,
}

pub async fn save_run(
    db: impl PgExecutor<'_>,
    id: i64,
    change: &RunChange<'_>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE product_releases SET steps = $2, state = $3, failure = $4, forge_release = $5, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(Json(change.steps))
    .bind(change.state.as_str())
    .bind(change.failure)
    .bind(change.forge_release)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn drop_unreleased_notes(db: impl PgExecutor<'_>, product: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM release_notes WHERE product_id = $1 AND version = $2")
        .bind(product)
        .bind(UNRELEASED)
        .execute(db)
        .await?;
    Ok(())
}

/// Gives a failed run up: its version stays used, the Product can release again.
pub async fn abandon(db: impl PgExecutor<'_>, id: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE product_releases SET state = 'abandoned', updated_at = now() WHERE id = $1 AND state = 'failed'",
    )
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}
