//! People: create Bauherren and Product owners, change their roles, Workspaces, assignments, unlock.

use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::support::{id_of, number, numbers, trimmed, workspace};
use crate::api::extract::{Access, Account, Admin, Role};
use crate::api::forms::{FormBody, FormError, FormResult, FormState};
use crate::auth::access::{Assignment, AssignmentRow, assignments};
use crate::auth::people::{self, AccountChange, NewAccount, assert_another_admin};
use crate::auth::{accounts, password};
use crate::error::ApiError;
use crate::settings::Form;
use crate::settings::guards::NOT_IN_WORKSPACE;
use crate::state::AppState;

const NOT_FOUND: &str = "Not Found";
const NOT_A_PRODUCT_OWNER: &str = "Not a Product owner.";
const OWN_ROLE: &str = "You cannot change your own role.";
const LOGIN_CHECK: Duration = Duration::from_secs(10);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/settings/people/bauherren", post(create_bauherr))
        .route(
            "/settings/people/product-owners",
            post(create_product_owner),
        )
        .route("/settings/people/{id}", post(save_bauherr))
        .route("/settings/people/{id}/assignment", post(save_assignment))
        .route("/settings/people/{id}/role", post(change_role))
        .route("/settings/people/{id}/unlock", post(unlock))
}

fn known(access: &Access, ids: &[i64]) -> Result<(), FormError> {
    if ids
        .iter()
        .all(|id| access.workspaces.iter().any(|w| w.id == *id))
    {
        Ok(())
    } else {
        Err(FormError::sentence(NOT_IN_WORKSPACE))
    }
}

fn temporary_password() -> Result<String, ApiError> {
    let mut bytes = [0_u8; 12];
    getrandom::fill(&mut bytes).map_err(|error| ApiError::Internal(Box::new(error)))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

async fn target(state: &AppState, id: i64) -> Result<Account, FormError> {
    accounts::find(&state.pool, id)
        .await?
        .ok_or_else(|| FormError::sentence(NOT_FOUND))
}

async fn create_with_password(
    state: &AppState,
    email: &str,
    role: Role,
    workspaces: &[i64],
    assignments: &[AssignmentRow],
) -> FormResult {
    let password = temporary_password()?;
    let new = NewAccount {
        email,
        role,
        password_hash: Some(password::hash(&password)?),
        oidc_subject: None,
        workspaces,
        assignments,
    };
    people::create(&state.pool, &new, state.clock.now())
        .await
        .map_err(FormError::account)?;
    Ok(FormState::notice(format!(
        "Temporary password (shown once): {password}"
    )))
}

async fn create_bauherr(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let role = match trimmed(&form, "role") {
        "admin" => Role::Admin,
        "bauherr" => Role::Bauherr,
        _ => return Err(FormError::sentence("Choose Admin or Bauherr.")),
    };
    let workspaces = numbers(&form, "workspaces")?;
    known(&access, &workspaces)?;
    create_with_password(&state, trimmed(&form, "email"), role, &workspaces, &[]).await
}

fn assignment_from(access: &Access, form: &Form) -> Result<AssignmentRow, FormError> {
    let workspace_id = number(form.text("workspace"))?;
    known(access, &[workspace_id])?;
    let reach = if trimmed(form, "scope") == "workspace" {
        Assignment::Workspace
    } else {
        let mut products = numbers(form, "products")?;
        products.sort_unstable();
        products.dedup();
        Assignment::Products(products)
    };
    Ok(AssignmentRow {
        workspace_id,
        reach,
    })
}

async fn create_product_owner(
    State(state): State<AppState>,
    Admin(access): Admin,
    FormBody(form): FormBody,
) -> FormResult {
    let assignment = assignment_from(&access, &form)?;
    let email = trimmed(&form, "email");
    create_with_password(&state, email, Role::ProductOwner, &[], &[assignment]).await
}

async fn save_assignment(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let id = id_of(&id)?;
    if target(&state, id).await?.role != Role::ProductOwner {
        return Err(FormError::sentence(NOT_A_PRODUCT_OWNER));
    }
    let workspace = number(form.text("workspace")).ok();
    let mut rows = assignments(&state.pool, id).await?;
    rows.retain(|row| Some(row.workspace_id) != workspace);
    if trimmed(&form, "scope") != "none" {
        rows.push(assignment_from(&access, &form)?);
    }
    let change = AccountChange {
        assignments: Some(rows),
        ..AccountChange::default()
    };
    people::update(&state.pool, id, &change, state.clock.now())
        .await
        .map_err(FormError::account)?;
    Ok(FormState::saved())
}

async fn change_role(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let id = id_of(&id)?;
    let role = match trimmed(&form, "role") {
        "bauherr" => Role::Bauherr,
        "product-owner" => Role::ProductOwner,
        _ => return Err(FormError::sentence("Choose Bauherr or Product owner.")),
    };
    if id == access.account.id {
        return Err(FormError::sentence(OWN_ROLE));
    }
    let account = target(&state, id).await?;
    if account.role.as_str() != trimmed(&form, "from") {
        return Err(FormError::sentence(
            "This account changed meanwhile. Reload the page.",
        ));
    }
    if account.role == Role::Admin {
        assert_another_admin(&state.pool, id).await?;
    }
    if account.role != role {
        let change = AccountChange {
            role: Some(role),
            ..AccountChange::default()
        };
        people::update(&state.pool, id, &change, state.clock.now())
            .await
            .map_err(FormError::account)?;
    }
    Ok(FormState::saved())
}

async fn assert_may_edit(
    state: &AppState,
    access: &Access,
    form: &Form,
    account: &Account,
    workspaces: &[i64],
) -> Result<Role, FormError> {
    if account.role == Role::ProductOwner {
        return Err(FormError::sentence("Use the Product owner form."));
    }
    let role = match trimmed(form, "role") {
        "admin" => Role::Admin,
        "bauherr" => Role::Bauherr,
        _ => return Err(FormError::sentence("Choose Admin or Bauherr.")),
    };
    let own = account.id == access.account.id;
    if own && role != account.role {
        return Err(FormError::sentence(OWN_ROLE));
    }
    if account.role == Role::Admin && (role != Role::Admin || (own && workspaces.is_empty())) {
        assert_another_admin(&state.pool, account.id).await?;
    }
    Ok(role)
}

/// Whether the first GitHub Connection of the Workspace knows the login; true when there is none or it
/// cannot be asked.
async fn forge_knows(state: &AppState, workspace: i64, login: &str) -> Result<bool, FormError> {
    let first: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM connections WHERE workspace_id = $1 AND kind = 'github' ORDER BY id LIMIT 1",
    )
    .bind(workspace)
    .fetch_optional(&state.pool)
    .await?;
    let Some(connection) = first else {
        return Ok(true);
    };
    let ask = async {
        let forge = crate::forge_io::reader::reader_for(&*state.forges, connection)
            .await
            .ok()?;
        forge.user_exists(login).await.ok()
    };
    Ok(tokio::time::timeout(LOGIN_CHECK, ask)
        .await
        .ok()
        .flatten()
        .unwrap_or(true))
}

async fn save_bauherr(
    State(state): State<AppState>,
    Admin(access): Admin,
    Path(id): Path<String>,
    FormBody(form): FormBody,
) -> FormResult {
    let id = id_of(&id)?;
    let workspaces = numbers(&form, "workspaces")?;
    known(&access, &workspaces)?;
    let account = target(&state, id).await?;
    let role = assert_may_edit(&state, &access, &form, &account, &workspaces).await?;
    let login = trimmed(&form, "githubLogin");
    let login = login.strip_prefix('@').unwrap_or(login);
    if !login.is_empty() && account.github_login.as_deref() != Some(login) {
        let current = workspace(&access)?;
        if !forge_knows(&state, current.id, login).await? {
            return Err(FormError::Shown(FormState::field(
                "githubLogin",
                &format!("GitHub does not know @{login}. Check the spelling."),
            )));
        }
    }
    let subject = trimmed(&form, "oidcSubject");
    let change = AccountChange {
        role: Some(role),
        workspaces: Some(workspaces),
        github_login: Some((!login.is_empty()).then(|| login.to_owned())),
        oidc_subject: Some((!subject.is_empty()).then(|| subject.to_owned())),
        ..AccountChange::default()
    };
    people::update(&state.pool, id, &change, state.clock.now())
        .await
        .map_err(FormError::account)?;
    Ok(FormState::saved())
}

async fn unlock(
    State(state): State<AppState>,
    _admin: Admin,
    Path(id): Path<String>,
) -> FormResult {
    let id = id_of(&id)?;
    target(&state, id).await?;
    people::unlock(&state.pool, id, state.clock.now()).await?;
    Ok(FormState::saved())
}
