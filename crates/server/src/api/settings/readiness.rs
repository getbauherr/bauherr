//! The readiness actions of a Product: apply a proposed setting, check now, open a ticket for a gap.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;
use bauherr_core::decisions::Person;
use bauherr_core::readiness::{
    CheckId, SettingData, SettingTarget, check_id_of, proposed_change, setting_data,
};
use futures_util::future::BoxFuture;
use sqlx::PgConnection;

use super::support::{id_of, trimmed, workspace};
use crate::api::extract::{Admin, Bauherr};
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::api::releases::forge_writer;
use crate::error::ApiError;
use crate::forge_io::writer::WriteError;
use crate::mirror::{BoxError, LiveNeighbours};
use crate::readiness::{
    FactsFilter, ReadinessError, Refresh, find_finding, open_readiness_ticket, refresh_readiness,
    save_risk_suggestions,
};
use crate::releases::ReleaseStates;
use crate::settings::Error;
use crate::settings::guards::NOT_IN_WORKSPACE;
use crate::settings::products::{self, ProductChange};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/products/{id}/readiness/fix", post(fix))
        .route("/settings/products/{id}/readiness/check", post(check))
        .route("/settings/products/{id}/readiness/ticket", post(ticket))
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

fn suggestions<'a>(
    conn: &'a mut PgConnection,
    source: i64,
    paths: Option<&'a [String]>,
) -> BoxFuture<'a, Result<(), BoxError>> {
    Box::pin(save_risk_suggestions(conn, source, paths))
}

async fn fix(
    State(state): State<AppState>,
    Admin(access): Admin,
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
    let filter = FactsFilter {
        workspace: workspace.id,
        product: product_id,
        now,
    };
    let finding = find_finding(&mut *state.pool.acquire().await?, &filter, check).await?;
    let change =
        proposed_change(finding.as_ref()).map_err(|invalid| FormError::sentence(invalid.0))?;
    let target = SettingTarget {
        path_sets: product.path_sets.0.clone(),
        risk_areas: product.risk_areas.0.clone(),
    };
    let change = product_change(setting_data(change, &target));
    products::update(&state.pool, workspace.id, product_id, &change, now).await?;
    Ok(FormState::saved())
}

async fn check(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    products::find(&state.pool, workspace.id, product)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let mut neighbours = LiveNeighbours::new(state.clone());
    neighbours.save_risk_suggestions = Some(suggestions);
    let deps = Refresh {
        pool: &state.pool,
        forges: state.forges.as_ref(),
        neighbours: &neighbours,
        release_state: &ReleaseStates(state.pool.clone()),
        clock: state.clock.as_ref(),
    };
    let errors = refresh_readiness(&deps, Some((workspace.id, product)))
        .await?
        .errors;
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
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    let check = check_of(trimmed(&form, "check"))?;
    let person = Person {
        id: access.account.id.to_string(),
        role: access.account.role.as_str().to_owned(),
        workspace_ids: vec![workspace.id],
        name: None,
    };
    open_readiness_ticket(
        &state.pool,
        &forge_writer(&state),
        &person,
        workspace.id,
        product,
        check,
        state.clock.now(),
    )
    .await
    .map_err(|error| match error {
        ReadinessError::Db(error) | ReadinessError::Write(WriteError::Db(error)) => error.into(),
        ReadinessError::Write(WriteError::Connect(error @ ApiError::Internal(_))) => error.into(),
        other => FormError::sentence(other.to_string()),
    })?;
    Ok(FormState::saved())
}
