//! The settings pages: reads of keys, audit, people, Connections, health, models, Products, Workspace, and
//! the writes of every former server action.

mod connections;
mod own;
mod people;
mod product;
mod products;
mod readiness;
mod support;
mod workspace;

use std::time::Duration;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::extract::{Admin, Bauherr};
use super::iso;
use crate::auth::keys::{has_api_key, list_agent_keys};
use crate::error::{ApiError, Result};
use crate::gateway::Gateway;
use crate::gateway::health::GatewayHealth;
use crate::gateway::instance_state::get_state;
use crate::gateway::prices::load_price_status;
use crate::settings::archive::{RESTORE_DAYS, archived_workspaces, delete_impact};
use crate::settings::audit::load_audit;
use crate::settings::views::{
    ProductsView, load_assignable, load_connections, load_health, load_products,
    load_workspace_settings,
};
use crate::state::AppState;
use crate::views::settings_pages::{
    AgentKeyView, AuditRow, PersonRow, SessionRow, agent_sessions, load_people,
};

/// How long the repository list of a Connection may take before it counts as unavailable.
const REPO_LIST: Duration = Duration::from_secs(3);
/// How long a gateway check stays valid for the status the Models page shows.
const GATEWAY_CHECK_VALID: TimeDelta = TimeDelta::minutes(5);

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(own::routes())
        .merge(workspace::routes())
        .merge(connections::routes())
        .merge(people::routes())
        .merge(product::routes())
        .merge(products::routes())
        .merge(readiness::routes())
        .route("/settings/api-key", get(api_key))
        .route("/settings/audit", get(audit))
        .route("/settings/people", get(people))
        .route("/settings/connections", get(connections))
        .route(
            "/settings/connections/{connection}/repositories",
            get(repositories),
        )
        .route("/settings/health", get(health))
        .route("/settings/models", get(models))
        .route("/settings/products", get(products))
        .route("/settings/workspace", get(workspace))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApiKeyView {
    pub has_personal_key: bool,
    pub keys: Vec<AgentKeyView>,
    pub sessions: Vec<SessionRow>,
}

async fn api_key(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<ApiKeyView>> {
    let account = access.account.id;
    let (keys, sessions) = match &access.current {
        Some(current) => (
            list_agent_keys(&state.pool, account, current.id).await?,
            agent_sessions(&state.pool, current.id, account, state.clock.now()).await?,
        ),
        None => (Vec::new(), Vec::new()),
    };
    Ok(Json(ApiKeyView {
        has_personal_key: has_api_key(&state.pool, account).await?,
        keys: keys.into_iter().map(Into::into).collect(),
        sessions,
    }))
}

#[derive(Debug, Default, Deserialize)]
struct AuditQuery {
    actor: Option<String>,
}

async fn audit(
    State(state): State<AppState>,
    Admin(access): Admin,
    query: Result<Query<AuditQuery>, QueryRejection>,
) -> Result<Json<Vec<AuditRow>>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let query = query.map(|Query(query)| query).unwrap_or_default();
    let rows = load_audit(&state.pool, workspace.id, query.actor.as_deref()).await?;
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct PeopleView {
    pub people: Vec<PersonRow>,
    #[ts(type = "import(\"../types/pages\").AssignableWorkspace[]")]
    pub assignable: Vec<crate::settings::views::Assignable>,
}

async fn people(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<PeopleView>> {
    let admin = access.account.role == super::extract::Role::Admin;
    let visible: Vec<i64> = access.workspaces.iter().map(|w| w.id).collect();
    let people = load_people(
        &state.pool,
        admin,
        access.current.as_ref().map(|w| w.id),
        &visible,
        state.clock.now(),
    )
    .await?;
    let assignable = if admin {
        let named: Vec<(i64, String)> = access
            .workspaces
            .iter()
            .map(|w| (w.id, w.name.clone()))
            .collect();
        load_assignable(&state.pool, &named).await?
    } else {
        Vec::new()
    };
    Ok(Json(PeopleView { people, assignable }))
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ConnectionsView {
    #[ts(type = "import(\"../types/pages\").ConnectionRow[]")]
    pub connections: Vec<crate::settings::views::ConnectionRow>,
    #[ts(type = "Record<string, import(\"../types/pages\").WebhookState>")]
    pub webhooks: std::collections::BTreeMap<i64, crate::settings::views::WebhookState>,
    #[ts(type = "Record<string, import(\"../types/pages\").PresetInfo>")]
    pub presets: std::collections::BTreeMap<&'static str, crate::settings::views::PresetInfo>,
}

async fn connections(
    State(state): State<AppState>,
    Admin(access): Admin,
) -> Result<Json<ConnectionsView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    Ok(Json(ConnectionsView {
        connections: load_connections(&state.pool, workspace.id).await?,
        webhooks: crate::settings::views::webhook_states(&state.pool, workspace.id).await?,
        presets: crate::settings::views::connection_presets(),
    }))
}

/// The repositories a forge Connection can read, sorted; `null` on any forge error or after three seconds.
async fn repositories(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(connection): Path<String>,
) -> Result<Json<Option<Vec<String>>>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let id: i64 = connection.parse().map_err(|_| ApiError::NotFound)?;
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM connections WHERE id = $1 AND workspace_id = $2 \
         AND kind IN ('github', 'gitlab'))",
    )
    .bind(id)
    .bind(workspace.id)
    .fetch_one(&state.pool)
    .await?;
    if !found {
        return Err(ApiError::NotFound);
    }
    let listed = async {
        let forge = state.forges.forge(id).await.ok()?;
        forge.list_repositories().await.ok()
    };
    let names = tokio::time::timeout(REPO_LIST, listed)
        .await
        .ok()
        .flatten()
        .map(|repos| {
            let mut names: Vec<String> = repos.into_iter().map(|repo| repo.full_name).collect();
            names.sort();
            names
        });
    Ok(Json(names))
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HealthView {
    #[ts(type = "import(\"../types/pages\").Health")]
    pub health: crate::settings::views::Health,
    #[ts(type = "import(\"../types/pages\").Spend | null")]
    pub spend: Option<crate::settings::views::Spend>,
    pub gateway_on: bool,
}

async fn health(State(state): State<AppState>, Admin(access): Admin) -> Result<Json<HealthView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let gateway = Gateway::new(&state.config.gateway);
    let settings = load_workspace_settings(&state.pool, &gateway, workspace.id).await?;
    Ok(Json(HealthView {
        health: load_health(&state.pool, workspace.id, state.clock.now()).await?,
        spend: settings.spend,
        gateway_on: settings.gateway_on,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Prices {
    pub enabled: bool,
    #[ts(type = "import(\"../types/pages\").Prices[\"status\"]")]
    pub status: Option<crate::gateway::prices::PriceStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GatewayStatus {
    pub on: bool,
    pub up: Option<bool>,
    pub message: Option<String>,
    pub checked_at: Option<String>,
}

const NOT_CHECKED: &str =
    "The gateway has not been checked yet; the first check runs within a minute.";
const OFF: &str = "The gateway is off on this instance (GATEWAY_ADMIN_URL is not set).";

fn gateway_status(on: bool, stored: Option<GatewayHealth>, now: DateTime<Utc>) -> GatewayStatus {
    if !on {
        return GatewayStatus {
            on,
            up: Some(false),
            message: Some(OFF.to_owned()),
            checked_at: None,
        };
    }
    let fresh = |health: &GatewayHealth| {
        DateTime::parse_from_rfc3339(&health.checked_at)
            .is_ok_and(|at| now - at.to_utc() < GATEWAY_CHECK_VALID)
    };
    GatewayStatus {
        on,
        up: stored.as_ref().map(|health| health.up && fresh(health)),
        message: match &stored {
            Some(health) => health.message.clone(),
            None => Some(NOT_CHECKED.to_owned()),
        },
        checked_at: stored.map(|health| health.checked_at),
    }
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ModelsView {
    #[ts(type = "import(\"../types/pages\").WorkspaceSettings")]
    pub workspace: crate::settings::views::WorkspaceSettings,
    pub prices: Prices,
    pub gateway: GatewayStatus,
}

async fn models(State(state): State<AppState>, Admin(access): Admin) -> Result<Json<ModelsView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    let gateway = Gateway::new(&state.config.gateway);
    let stored: Option<GatewayHealth> = if gateway.enabled() {
        get_state(&state.pool, "gateway").await?
    } else {
        None
    };
    Ok(Json(ModelsView {
        workspace: load_workspace_settings(&state.pool, &gateway, workspace.id).await?,
        prices: Prices {
            enabled: state.config.gateway.prices_refresh(),
            status: load_price_status(&state.pool).await?,
        },
        gateway: gateway_status(gateway.enabled(), stored, state.clock.now()),
    }))
}

async fn products(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<ProductsView>> {
    let workspace = access.current.ok_or(ApiError::NotFound)?;
    Ok(Json(load_products(&state.pool, workspace.id).await?))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ArchivedWorkspace {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub archived_at: String,
    pub purge_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DeleteImpact {
    pub products: i64,
    pub sessions: i64,
    pub connections: i64,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkspaceView {
    #[ts(type = "import(\"../types/pages\").WorkspaceSettings | null")]
    pub settings: Option<crate::settings::views::WorkspaceSettings>,
    pub archived: Vec<ArchivedWorkspace>,
    pub impact: Option<DeleteImpact>,
    pub restore_days: i64,
}

async fn workspace(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<WorkspaceView>> {
    let admin = access.account.role == super::extract::Role::Admin;
    let gateway = Gateway::new(&state.config.gateway);
    let settings = match &access.current {
        Some(current) => Some(load_workspace_settings(&state.pool, &gateway, current.id).await?),
        None => None,
    };
    let (archived, impact) = match (&access.current, admin) {
        (current, true) => (
            archived_workspaces(&state.pool)
                .await?
                .into_iter()
                .map(|row| ArchivedWorkspace {
                    id: row.id,
                    name: row.name,
                    slug: row.slug,
                    archived_at: iso(row.archived_at),
                    purge_at: iso(row.purge_at),
                })
                .collect(),
            match current {
                Some(current) => {
                    let impact = delete_impact(&state.pool, current.id).await?;
                    Some(DeleteImpact {
                        products: impact.products,
                        sessions: impact.sessions,
                        connections: impact.connections,
                    })
                }
                None => None,
            },
        ),
        _ => (Vec::new(), None),
    };
    Ok(Json(WorkspaceView {
        settings,
        archived,
        impact,
        restore_days: RESTORE_DAYS,
    }))
}
