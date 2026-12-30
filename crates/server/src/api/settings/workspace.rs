//! Workspace settings: name, models and budget, gateway key, prices, create, delete, restore.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;

use super::support::{id_of, services, trimmed, workspace};
use crate::api::extract::Admin;
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::gateway::prices::Refresh;
use crate::settings::archive;
use crate::settings::workspaces::{self, ModelsInput};
use crate::state::AppState;

const PRICES_OFF: &str =
    "Price updates are switched off on this instance (BAUHERR_PRICES_REFRESH=0).";
const BUDGET_RENAME: [(&str, &str); 2] = [
    ("budgetUsd30d", "budgetAmount"),
    ("budgetTokens30d", "budgetAmount"),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/workspace/general", post(general))
        .route("/settings/workspace/models", post(models))
        .route("/settings/workspace/key/rotate", post(rotate_key))
        .route("/settings/workspace/delete", post(delete))
        .route("/settings/workspaces", post(create))
        .route("/settings/workspaces/{id}/restore", post(restore))
        .route("/settings/prices/refresh", post(refresh_prices))
}

async fn general(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let name = trimmed(&form, "name");
    workspaces::rename(&state.pool, workspace.id, name, state.clock.now()).await?;
    Ok(FormState::saved())
}

async fn models(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let text = |key| trimmed(&form, key).to_owned();
    let input = ModelsInput {
        budget_unit: text("budgetUnit"),
        budget_amount: text("budgetAmount"),
        cheap: text("tier_cheap"),
        standard: text("tier_standard"),
        strong: text("tier_strong"),
    };
    workspaces::save_models(&services(&state), workspace.id, &input)
        .await
        .map_err(|error| FormError::renamed(error, &BUDGET_RENAME))?;
    Ok(FormState::saved())
}

async fn rotate_key(State(state): State<AppState>, Admin(access): Admin) -> FormResult {
    let workspace = workspace(&access)?;
    state
        .gateway
        .rotate_key(&state.pool, &state.keys, workspace.id)
        .await?;
    Ok(FormState::saved())
}

async fn delete(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let typed = trimmed(&form, "confirm");
    archive::archive(&services(&state), &access.account, workspace.id, typed).await?;
    Ok(FormState::saved())
}

async fn create(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let (name, slug) = (trimmed(&form, "name"), trimmed(&form, "slug"));
    workspaces::create(&services(&state), access.account.id, name, slug).await?;
    Ok(FormState::saved())
}

async fn restore(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let id = id_of(&id)?;
    archive::restore(&services(&state), &access.account, id).await?;
    Ok(FormState::saved())
}

async fn refresh_prices(State(state): State<AppState>, _admin: Admin) -> FormResult {
    let refresh = Refresh {
        force: true,
        now: state.clock.now(),
    };
    match state.gateway.refresh_prices(&state.pool, refresh).await? {
        None => Err(FormError::sentence(PRICES_OFF)),
        Some(status) => match status.error {
            Some(error) => Err(FormError::sentence(error.message)),
            None => Ok(FormState::saved()),
        },
    }
}
