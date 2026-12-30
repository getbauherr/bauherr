//! Products: create, repositories, state, the settings sections, alerts and removal of rows.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;
use sqlx::PgConnection;

use super::people;
use super::support::{id_of, number, optional_id, services, trimmed, workspace};
use crate::alerts::create_alert_secret;
use crate::api::extract::Admin;
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::db;
use crate::error::ApiError;
use crate::settings::Error;
use crate::settings::guards::{NOT_IN_WORKSPACE, Owned, assert_in_workspace};
use crate::settings::products::{self, NewProduct, Product, ProductChange};
use crate::settings::remove::{self, Target};
use crate::settings::sections::{
    parse_executor, parse_gates, parse_intake, parse_proof, parse_release_mode,
};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/products", post(create))
        .route("/settings/products/{id}/repositories", post(add_repository))
        .route("/settings/products/{id}/path-sets", post(path_sets))
        .route("/settings/products/{id}/state", post(set_state))
        .route("/settings/products/{id}/executor", post(executor))
        .route("/settings/products/{id}/release-mode", post(release_mode))
        .route("/settings/products/{id}/intake", post(intake))
        .route("/settings/products/{id}/gates", post(gates))
        .route("/settings/products/{id}/proof", post(proof))
        .route(
            "/settings/products/{id}/forge-checks/copy",
            post(copy_forge_checks),
        )
        .route("/settings/products/{id}/alerts", post(alerts))
        .route("/settings/products/{id}/alerts/secret", post(alert_secret))
        .route("/settings/remove", post(remove))
}

fn connect_page(product: i64) -> String {
    format!("/settings/products/{product}/connect")
}

async fn create(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let text = |key| trimmed(&form, key).to_owned();
    let new = NewProduct {
        name: text("name"),
        slug: text("slug"),
        connection: optional_id(form.text("connection")),
        full_name: text("fullName"),
        repo_other: text("repoOther"),
    };
    let created = products::create_with_repository(&services(&state), workspace.id, &new).await?;
    if form.text("open") == "1" {
        return Ok(FormState::redirect(connect_page(created.product)));
    }
    Ok(FormState::saved())
}

async fn add_repository(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    let first = products::add_repository(
        &services(&state),
        workspace.id,
        product,
        optional_id(form.text("connection")),
        trimmed(&form, "fullName"),
        form.checked("readTickets"),
    )
    .await?;
    if first {
        return Ok(FormState::redirect(connect_page(product)));
    }
    Ok(FormState::saved())
}

async fn path_sets(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    assert_in_workspace(&state.pool, Owned::Products, &[product], workspace.id).await?;
    products::save_path_sets(
        &state.pool,
        workspace.id,
        product,
        trimmed(&form, "sets"),
        state.clock.now(),
    )
    .await?;
    Ok(FormState::saved())
}

async fn set_state(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    let activated = {
        let mut conn = state.pool.acquire().await?;
        products::set_state(
            &mut conn,
            workspace.id,
            product,
            trimmed(&form, "state"),
            state.clock.now(),
        )
        .await?
    };
    if activated {
        state
            .engine
            .send_deferred(product)
            .await
            .map_err(|error| FormError::sentence(error.to_string()))?;
    }
    Ok(FormState::saved())
}

async fn save_section(
    state: &AppState,
    access: &crate::api::extract::Access,
    id: &str,
    build: impl FnOnce(&Product) -> Result<ProductChange, Error>,
) -> FormResult {
    let workspace = workspace(access)?;
    let id = id_of(id)?;
    let product = products::find(&state.pool, workspace.id, id)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let change = build(&product)?;
    products::update(&state.pool, workspace.id, id, &change, state.clock.now()).await?;
    Ok(FormState::saved())
}

async fn executor(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    save_section(&state, &access, &id, |_| parse_executor(&form)).await
}

async fn release_mode(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    save_section(&state, &access, &id, |_| parse_release_mode(&form)).await
}

async fn intake(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    save_section(&state, &access, &id, |_| parse_intake(&form)).await
}

async fn gates(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    save_section(&state, &access, &id, |product| {
        parse_gates(&form, &product.path_sets.0)
    })
    .await
}

async fn proof(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    save_section(&state, &access, &id, |_| parse_proof(&form)).await
}

async fn copy_forge_checks(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let mut conn = state.pool.acquire().await?;
    let id = id_of(&id)?;
    products::copy_forge_checks(&mut conn, workspace.id, id, state.clock.now()).await?;
    Ok(FormState::saved())
}

async fn alerts(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    assert_in_workspace(&state.pool, Owned::Products, &[product], workspace.id).await?;
    let change = ProductChange {
        incident_intake: Some(form.checked("incidentIntake")),
        ..ProductChange::default()
    };
    products::update(
        &state.pool,
        workspace.id,
        product,
        &change,
        state.clock.now(),
    )
    .await?;
    Ok(FormState::saved())
}

async fn alert_secret(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
) -> FormResult {
    let workspace = workspace(&access)?;
    let product = id_of(&id)?;
    assert_in_workspace(&state.pool, Owned::Products, &[product], workspace.id).await?;
    let secret = create_alert_secret(&state.pool, &state.keys, workspace.id, product)
        .await
        .map_err(ApiError::from)?;
    Ok(FormState::notice(secret.expose()))
}

async fn remove(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let target = Target::parse(trimmed(&form, "collection"))?;
    let id = number(form.text("id"))?;
    let workspace = if target == Target::Account {
        people::target(&state, id).await?;
        access.current.as_ref().map_or(0, |current| current.id)
    } else {
        workspace(&access)?.id
    };
    db::transaction(&state.pool, async |conn: &mut PgConnection| {
        remove::remove(conn, workspace, access.account.id, target, id).await
    })
    .await?;
    if target == Target::Product {
        return Ok(FormState::redirect("/settings/products"));
    }
    Ok(FormState::saved())
}
