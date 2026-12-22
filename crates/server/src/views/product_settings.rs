//! The settings of one Product with its repositories and the ticket sources it is read from.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};
use ts_rs::TS;

use crate::api::iso;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum ProductState {
    Observing,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Executor {
    Session,
    Runner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum ReleaseMode {
    Factory,
    Direct,
}

/// A ticket source: the repository a Product reads, through which Connection, and what it has mirrored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceState {
    pub id: i64,
    pub repo: String,
    pub connection: Option<String>,
    pub imported_at: Option<String>,
    pub last_polled_at: Option<String>,
    pub last_error: Option<String>,
    pub issues_mirrored: i64,
    pub pull_requests_mirrored: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryName {
    pub id: i64,
    pub full_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProductSettings {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub state: ProductState,
    pub executor: Executor,
    pub release_mode: ReleaseMode,
    pub risk_areas: Vec<String>,
    pub path_sets: BTreeMap<String, Vec<String>>,
    pub required_checks: String,
    pub deploy_checks: String,
    pub deploy_wait_minutes: i32,
    pub staging_url: String,
    pub auto_close: bool,
    pub excluded_labels: Vec<String>,
    pub outside_issues_per_day: i32,
    pub reporter_remind_days: i32,
    pub reporter_silent_days: i32,
    pub backlog_brief_limit: i32,
    pub auto_accept: bool,
    pub auto_accept_max_send_back: i32,
    pub repositories: Vec<RepositoryName>,
    pub sources: Vec<SourceState>,
}

#[derive(FromRow)]
struct ProductRow {
    id: i64,
    name: String,
    slug: String,
    state: String,
    executor: String,
    release_mode: String,
    risk_areas: Json<Vec<String>>,
    path_sets: Json<BTreeMap<String, Vec<String>>>,
    required_checks: Option<String>,
    deploy_checks: Option<String>,
    deploy_wait_minutes: i32,
    staging_url: Option<String>,
    auto_close: bool,
    intake_excluded_labels: Json<Vec<String>>,
    outside_issues_per_day: i32,
    reporter_remind_days: i32,
    reporter_silent_days: i32,
    backlog_brief_limit: i32,
    auto_accept: bool,
    auto_accept_max_send_back: i32,
}

#[derive(FromRow)]
struct SourceRow {
    id: i64,
    repo: String,
    connection: Option<String>,
    imported_at: Option<DateTime<Utc>>,
    last_polled_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    issues: i64,
    pulls: i64,
}

async fn sources_of(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Vec<SourceState>> {
    let rows: Vec<SourceRow> = sqlx::query_as(
        "SELECT s.id, s.repo, c.name AS connection, s.imported_at, s.last_polled_at, s.last_error, \
           count(m.id) FILTER (WHERE m.kind = 'issue') AS issues, \
           count(m.id) FILTER (WHERE m.kind = 'pr') AS pulls \
         FROM ticket_sources s \
         LEFT JOIN connections c ON c.id = s.connection_id \
         LEFT JOIN mirror_items m ON m.source_id = s.id AND m.gone_at IS NULL \
         WHERE s.product_id = $1 AND s.workspace_id = $2 \
         GROUP BY s.id, c.name ORDER BY s.id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| SourceState {
            id: row.id,
            repo: row.repo,
            connection: row.connection,
            imported_at: row.imported_at.map(iso),
            last_polled_at: row.last_polled_at.map(iso),
            last_error: row.last_error,
            issues_mirrored: row.issues,
            pull_requests_mirrored: row.pulls,
        })
        .collect())
}

/// The settings of a Product of the Workspace; `None` when it is not one of its Products.
pub async fn product_settings(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Option<ProductSettings>> {
    let row: Option<ProductRow> = sqlx::query_as(
        "SELECT id, name, slug, state, executor, release_mode, risk_areas, path_sets, required_checks, \
           deploy_checks, deploy_wait_minutes, staging_url, auto_close, intake_excluded_labels, \
           outside_issues_per_day, reporter_remind_days, reporter_silent_days, backlog_brief_limit, \
           auto_accept, auto_accept_max_send_back \
         FROM products WHERE id = $1 AND workspace_id = $2",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(&mut *db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let repositories: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, full_name FROM repositories WHERE product_id = $1 AND workspace_id = $2 ORDER BY id",
    )
    .bind(product)
    .bind(workspace)
    .fetch_all(&mut *db)
    .await?;
    Ok(Some(ProductSettings {
        id: row.id,
        name: row.name,
        slug: row.slug,
        state: if row.state == "active" {
            ProductState::Active
        } else {
            ProductState::Observing
        },
        executor: if row.executor == "runner" {
            Executor::Runner
        } else {
            Executor::Session
        },
        release_mode: if row.release_mode == "direct" {
            ReleaseMode::Direct
        } else {
            ReleaseMode::Factory
        },
        risk_areas: row.risk_areas.0,
        path_sets: row.path_sets.0,
        required_checks: row.required_checks.unwrap_or_default(),
        deploy_checks: row.deploy_checks.unwrap_or_default(),
        deploy_wait_minutes: row.deploy_wait_minutes,
        staging_url: row.staging_url.unwrap_or_default(),
        auto_close: row.auto_close,
        excluded_labels: row.intake_excluded_labels.0,
        outside_issues_per_day: row.outside_issues_per_day,
        reporter_remind_days: row.reporter_remind_days,
        reporter_silent_days: row.reporter_silent_days,
        backlog_brief_limit: row.backlog_brief_limit,
        auto_accept: row.auto_accept,
        auto_accept_max_send_back: row.auto_accept_max_send_back,
        repositories: repositories
            .into_iter()
            .map(|(id, full_name)| RepositoryName { id, full_name })
            .collect(),
        sources: sources_of(db, workspace, product).await?,
    }))
}
