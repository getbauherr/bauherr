use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::http::header::{LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use super::extract::{Bauherr, Session};
use crate::auth::cookies::{self, SetCookie};
use crate::auth::limiter::client_ip;
use crate::auth::login::{ACCOUNT_LOCKED, SignIn, WRONG_CREDENTIALS, sign_in_with_password};
use crate::auth::oidc::account::{OidcSignIn, sign_in_account};
use crate::auth::oidc::claims::email_ok;
use crate::auth::oidc::{self, Failure, OIDC_COOKIE, OIDC_COOKIE_MAX_AGE_S, OIDC_COOKIE_PATH};
use crate::auth::{keys, sessions};
use crate::error::ApiError;
use crate::state::AppState;

pub const SEND_CREDENTIALS: &str = "Send the email and the password.";

/// Mounted under `/api`, behind the CSRF guard.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/config", get(config))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/settings/api-key/rotate", post(rotate_key))
        .route("/settings/api-key/revoke", post(revoke_key))
}

/// Mounted at `/auth/oidc`: the browser navigates here, so these are no API routes.
pub fn oidc_routes() -> Router<AppState> {
    Router::new()
        .route("/login", get(oidc_login))
        .route("/callback", get(oidc_callback))
}

#[derive(Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
struct LoginConfig {
    signed_in: bool,
    oidc: bool,
    oidc_name: Option<String>,
}

async fn config(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<LoginConfig>, ApiError> {
    let signed_in = match sessions::token(&headers) {
        Some(token) => sessions::resolve(&state.pool, token, state.clock.now())
            .await?
            .is_some(),
        None => false,
    };
    let oidc = oidc::enabled(&state.config);
    Ok(Json(LoginConfig {
        signed_in,
        oidc,
        oidc_name: oidc.then(|| oidc::display_name(&state.config.oidc)),
    }))
}

#[derive(Deserialize, TS)]
#[ts(export)]
struct LoginRequest {
    email: String,
    password: String,
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Ok(Json(request)) = body else {
        return Err(ApiError::Invalid(SEND_CREDENTIALS.to_owned()));
    };
    if request.email.trim().is_empty() || request.password.trim().is_empty() {
        return Err(ApiError::Invalid(SEND_CREDENTIALS.to_owned()));
    }
    let ip = client_ip(&headers, state.config.trusted_proxy_hops, state.clock.now());
    let refused = |status, sentence: &str| Err(ApiError::Refused(status, sentence.to_owned()));
    match sign_in_with_password(&state, &request.email, &request.password, ip.as_deref()).await? {
        SignIn::In { token, .. } => {
            let cookie = sessions::cookie(&state.config, &token)?;
            Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
        }
        SignIn::Wrong => refused(StatusCode::UNAUTHORIZED, WRONG_CREDENTIALS),
        SignIn::Locked => refused(StatusCode::UNAUTHORIZED, ACCOUNT_LOCKED),
        SignIn::Busy => refused(StatusCode::TOO_MANY_REQUESTS, WRONG_CREDENTIALS),
    }
}

async fn logout(State(state): State<AppState>, session: Session) -> Result<Response, ApiError> {
    sessions::end_all(&state.pool, session.account.id).await?;
    let cookie = sessions::cleared_cookie(&state.config)?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

async fn rotate_key(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<Value>, ApiError> {
    match keys::rotate_api_key(&state.pool, access.account.id, state.clock.now()).await {
        Ok(key) => Ok(Json(json!({ "saved": true, "notice": key }))),
        Err(ApiError::Invalid(sentence)) => Ok(Json(json!({ "error": sentence }))),
        Err(error) => Err(error),
    }
}

async fn revoke_key(
    State(state): State<AppState>,
    Bauherr(access): Bauherr,
) -> Result<Json<Value>, ApiError> {
    keys::revoke_api_key(&state.pool, access.account.id, state.clock.now()).await?;
    Ok(Json(json!({ "saved": true })))
}

fn oidc_cookie(state: &AppState, value: &str, max_age: i64) -> Result<HeaderValue, ApiError> {
    let cookie = SetCookie {
        name: OIDC_COOKIE,
        value,
        path: OIDC_COOKIE_PATH,
        max_age,
        http_only: true,
    };
    cookies::set(&state.config, &cookie)
}

fn redirect(to: &str, cookies: Vec<HeaderValue>) -> Result<Response, ApiError> {
    let to = HeaderValue::try_from(to).map_err(|error| ApiError::Internal(Box::new(error)))?;
    let cookies = cookies.into_iter().map(|cookie| (SET_COOKIE, cookie));
    Ok((
        StatusCode::FOUND,
        [(LOCATION, to)],
        AppendHeaders(cookies.collect::<Vec<_>>()),
    )
        .into_response())
}

fn to_login(
    state: &AppState,
    error: &str,
    cookies: Vec<HeaderValue>,
) -> Result<Response, ApiError> {
    let origin = state.config.public_origin();
    redirect(&format!("{origin}/login?error={error}"), cookies)
}

fn oidc_off(state: &AppState) -> bool {
    let off = !oidc::enabled(&state.config);
    if off {
        oidc::warn_if_misconfigured(&state.config);
    }
    off
}

async fn oidc_login(State(state): State<AppState>) -> Result<Response, ApiError> {
    if oidc_off(&state) {
        return Err(ApiError::NotFound);
    }
    match oidc::begin(&state.config).await {
        Ok((url, transaction)) => {
            let cookie = oidc_cookie(&state, &transaction.to_cookie(), OIDC_COOKIE_MAX_AGE_S)?;
            redirect(&url, vec![cookie])
        }
        Err(error) => {
            tracing::error!("oidc_login_failed {error}");
            to_login(&state, "oidc", Vec::new())
        }
    }
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
}

async fn oidc_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    callback: Result<Query<Callback>, QueryRejection>,
) -> Result<Response, ApiError> {
    if oidc_off(&state) {
        return Err(ApiError::NotFound);
    }
    let cleared = oidc_cookie(&state, "", 0)?;
    let refusal = match account_of(&state, &headers, callback).await {
        Ok(OidcSignIn::In(account)) => {
            let token = sessions::start(&state.pool, account.id, state.clock.now()).await?;
            let session = sessions::cookie(&state.config, &token)?;
            let home = format!("{}/", state.config.public_origin());
            return redirect(&home, vec![cleared, session]);
        }
        Ok(OidcSignIn::Refused(code)) => code,
        Err(error) => {
            tracing::error!("oidc_callback_failed {error}");
            "oidc"
        }
    };
    to_login(&state, refusal, vec![cleared])
}

async fn account_of(
    state: &AppState,
    headers: &HeaderMap,
    callback: Result<Query<Callback>, QueryRejection>,
) -> Result<OidcSignIn, Failure> {
    let Query(callback) = callback?;
    let transaction = cookies::read(headers, OIDC_COOKIE)
        .and_then(oidc::Transaction::from_cookie)
        .ok_or("no sign-in is under way")?;
    let code = callback.code.ok_or("the callback carries no code")?;
    let callback_state = callback.state.ok_or("the callback carries no state")?;
    let claims = oidc::finish(&state.config, &code, &callback_state, transaction).await?;
    if !email_ok(&claims) {
        return Ok(OidcSignIn::Refused("oidc"));
    }
    let now = state.clock.now();
    Ok(sign_in_account(&state.pool, &state.config.oidc, &claims, now).await?)
}
