//! Connections: save, verify, webhook secret.

use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;
use bauherr_forge::ForgeError;

use super::support::{id_of, optional_id, services, trimmed, workspace};
use crate::api::extract::Admin;
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::config::Secret;
use crate::forge_io::reader::reader_for;
use crate::settings::connections::{
    self, Connection, ForgeInput, is_github_app, record_verification, verification_sentence,
};
use crate::settings::guards::NOT_IN_WORKSPACE;
use crate::settings::llm::{self, LlmInput, PRESET_FIELDS};
use crate::settings::{Error, Form};
use crate::state::AppState;

const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
const NO_REPOSITORIES: &str =
    "the installation can not read any repository; add repositories to the App installation";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/connections", post(save))
        .route("/settings/connections/{id}/verify", post(verify))
        .route(
            "/settings/connections/{id}/webhook-secret",
            post(webhook_secret),
        )
}

fn has(form: &Form, key: &str) -> bool {
    !form.all(key).is_empty()
}

fn llm_input(form: &Form, id: Option<i64>) -> LlmInput {
    LlmInput {
        id,
        name: trimmed(form, "name").to_owned(),
        provider: trimmed(form, "provider").to_owned(),
        fields: PRESET_FIELDS
            .into_iter()
            .filter(|key| has(form, key))
            .map(|key| (key.to_owned(), trimmed(form, key).to_owned()))
            .collect(),
        writes_mockups: has(form, "writesMockups").then(|| {
            if trimmed(form, "writesMockups") == "0" {
                "0".to_owned()
            } else {
                "1".to_owned()
            }
        }),
        secret: Secret::new(trimmed(form, "secret")),
        slug: None,
    }
}

fn forge_input(form: &Form, id: Option<i64>) -> ForgeInput {
    let text = |key| trimmed(form, key).to_owned();
    ForgeInput {
        id,
        kind: text("kind"),
        name: text("name"),
        auth: text("auth"),
        base_url: text("baseUrl"),
        app_id: text("appId"),
        installation_id: text("installationId"),
        secret: Secret::new(trimmed(form, "secret")),
    }
}

async fn save(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let sv = services(&state);
    let id = optional_id(form.text("id"));
    if trimmed(&form, "kind") == "llm-provider" {
        llm::save(&sv, workspace.id, &llm_input(&form, id)).await?;
    } else {
        connections::save_forge(&sv, workspace.id, &forge_input(&form, id)).await?;
    }
    Ok(FormState::saved())
}

fn failed(error: &ForgeError) -> (String, bool) {
    let refused = matches!(
        error,
        ForgeError::Unauthorized { .. }
            | ForgeError::RateLimited {
                status: 401 | 403,
                ..
            }
    );
    (error.to_string(), refused)
}

async fn probe(state: &AppState, connection: &Connection) -> Result<(), (String, bool)> {
    if !connection.has_secret {
        return Err((format!("connection {} has no secret", connection.id), false));
    }
    let forge = reader_for(&*state.forges, connection.id)
        .await
        .map_err(|error| (error.to_string(), false))?;
    let reach = async {
        if is_github_app(&connection.kind, &connection.config.0) {
            let repositories = forge.list_repositories().await.map_err(|e| failed(&e))?;
            if repositories.is_empty() {
                return Err((NO_REPOSITORIES.to_owned(), false));
            }
            Ok(())
        } else {
            forge.whoami().await.map(drop).map_err(|e| failed(&e))
        }
    };
    tokio::time::timeout(VERIFY_TIMEOUT, reach)
        .await
        .unwrap_or_else(|_| {
            Err((
                "the forge did not answer within 10 seconds".to_owned(),
                false,
            ))
        })
}

async fn verify(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let id = id_of(&id)?;
    let connection = connections::find(&state.pool, id)
        .await?
        .filter(|found| found.workspace_id == workspace.id)
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    if connection.kind == "llm-provider" {
        llm::republish(&services(&state), workspace.id, id).await?;
        return Ok(FormState::saved());
    }
    let now = state.clock.now();
    match probe(&state, &connection).await {
        Ok(()) => record_verification(&state.pool, id, &Ok(now), now).await?,
        Err((message, refused)) => {
            record_verification(&state.pool, id, &Err(message.clone()), now).await?;
            let sentence =
                verification_sentence(&connection.kind, &connection.config.0, &message, refused);
            return Err(FormError::sentence(sentence));
        }
    }
    Ok(FormState::saved())
}

async fn webhook_secret(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let secret =
        connections::create_webhook_secret(&services(&state), workspace.id, id_of(&id)?).await?;
    Ok(FormState::notice(secret))
}
