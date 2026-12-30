//! The caller's own settings: forge login and agent keys.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;

use super::support::{id_of, trimmed, workspace};
use crate::api::extract::Bauherr;
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::auth::keys::{mint_agent_key, revoke_agent_key};
use crate::auth::people::{self, AccountChange};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/profile/login", post(save_login))
        .route("/settings/agent-keys", post(mint_key))
        .route("/settings/agent-keys/{id}/revoke", post(revoke_key))
}

async fn save_login(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    FormBody(form): FormBody,
) -> FormResult {
    let login = trimmed(&form, "githubLogin");
    let login = login.strip_prefix('@').unwrap_or(login);
    let change = AccountChange {
        github_login: Some((!login.is_empty()).then(|| login.to_owned())),
        ..AccountChange::default()
    };
    people::update(&state.pool, access.account.id, &change, state.clock.now())
        .await
        .map_err(FormError::account)?;
    Ok(FormState::saved())
}

async fn mint_key(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let key = mint_agent_key(
        &state.pool,
        &access.account,
        trimmed(&form, "label"),
        workspace.id,
        state.clock.now(),
    )
    .await?;
    Ok(FormState::notice(key))
}

async fn revoke_key(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    Path(id): Path<String>,
) -> FormResult {
    let id = id_of(&id)?;
    revoke_agent_key(&state.pool, access.account.id, id, state.clock.now()).await?;
    Ok(FormState::saved())
}
