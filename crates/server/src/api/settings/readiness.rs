//! The readiness actions of a Product: apply a proposed setting, check now, open a ticket for a gap.

use std::sync::Arc;

use async_trait::async_trait;
use axum::Router;
use axum::extract::{Extension, Path, State};
use axum::routing::post;
use bauherr_core::readiness::{
    Change, CheckId, SettingData, SettingTarget, check_id_of, setting_data,
};
use chrono::{DateTime, Utc};

use super::support::{id_of, trimmed, workspace};
use crate::api::extract::{Admin, Bauherr};
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::error::ApiError;
use crate::settings::Error;
use crate::settings::guards::NOT_IN_WORKSPACE;
use crate::settings::products::{self, ProductChange};
use crate::state::AppState;

const NOT_CONNECTED: &str = "Readiness checks are not available on this instance yet.";

/// Where a readiness action happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub workspace: i64,
    pub product: i64,
    pub now: DateTime<Utc>,
}

/// What the readiness area gives the settings routes. A refusal is `ApiError::Invalid` with its sentence.
#[async_trait]
pub trait ReadinessActions: Send + Sync {
    /// The change the open gap of `check` proposes.
    async fn proposed_change(&self, scope: Scope, check: CheckId) -> Result<Change, ApiError>;
    /// Reads the repositories again; the error of each one that could not be read.
    async fn refresh(&self, scope: Scope) -> Result<Vec<String>, ApiError>;
    /// Opens a forge ticket for the gap of `check`; `by` is the account that asked.
    async fn open_ticket(&self, scope: Scope, by: i64, check: CheckId) -> Result<(), ApiError>;
}

/// The readiness area as the router layer `Extension(Arc<dyn ReadinessActions>)` carries it.
pub type Readiness = Option<Extension<Arc<dyn ReadinessActions>>>;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/products/{id}/readiness/fix", post(fix))
        .route("/settings/products/{id}/readiness/check", post(check))
        .route("/settings/products/{id}/readiness/ticket", post(ticket))
}

fn port(readiness: Readiness) -> Result<Arc<dyn ReadinessActions>, FormError> {
    readiness
        .map(|Extension(port)| port)
        .ok_or_else(|| FormError::sentence(NOT_CONNECTED))
}

fn check_of(text: &str) -> Result<CheckId, FormError> {
    check_id_of(text).map_err(|invalid| FormError::sentence(invalid.0))
}

fn product_change(data: SettingData) -> ProductChange {
    match data {
        SettingData::RequiredChecks(names) => ProductChange {
            required_checks: Some(names),
            ..ProductChange::default()
        },
        SettingData::RiskAreas {
            path_sets,
            risk_areas,
        } => ProductChange {
            path_sets: Some(path_sets),
            risk_areas: Some(risk_areas),
            ..ProductChange::default()
        },
    }
}

async fn fix(
    State(state): State<AppState>,
    Admin(access): Admin,
    readiness: Readiness,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product_id = id_of(&id)?;
    let now = state.clock.now();
    let product = products::find(&state.pool, workspace.id, product_id)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let check = check_of(trimmed(&form, "check"))?;
    let scope = Scope {
        workspace: workspace.id,
        product: product_id,
        now,
    };
    let change = port(readiness)?.proposed_change(scope, check).await?;
    let target = SettingTarget {
        path_sets: product.path_sets.0.clone(),
        risk_areas: product.risk_areas.0.clone(),
    };
    let change = product_change(setting_data(&change, &target));
    products::update(&state.pool, workspace.id, product_id, &change, now).await?;
    Ok(FormState::saved())
}

async fn check(
    State(state): State<AppState>,
    Admin(access): Admin,
    readiness: Readiness,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    products::find(&state.pool, workspace.id, product)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let scope = Scope {
        workspace: workspace.id,
        product,
        now: state.clock.now(),
    };
    let errors = port(readiness)?.refresh(scope).await?;
    if errors.is_empty() {
        Ok(FormState::saved())
    } else {
        Err(FormError::sentence(format!(
            "Could not read the repository: {}",
            errors.join("; ")
        )))
    }
}

async fn ticket(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
    readiness: Readiness,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let scope = Scope {
        workspace: workspace.id,
        product: id_of(&id)?,
        now: state.clock.now(),
    };
    let check = check_of(trimmed(&form, "check"))?;
    port(readiness)?
        .open_ticket(scope, access.account.id, check)
        .await?;
    Ok(FormState::saved())
}
