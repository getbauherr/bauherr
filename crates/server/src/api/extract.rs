use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use serde::{Deserialize, Serialize};

use crate::auth::{access, cookies, keys, sessions};
use crate::error::ApiError;
use crate::state::AppState;

pub const WORKSPACE_COOKIE: &str = "bauherr-ws";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Admin,
    Bauherr,
    ProductOwner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Bauherr => "bauherr",
            Self::ProductOwner => "product-owner",
        }
    }

    /// A Bauherr or an Admin.
    pub fn is_bauherr(self) -> bool {
        self != Self::ProductOwner
    }
}

impl TryFrom<String> for Role {
    type Error = sqlx::Error;

    fn try_from(text: String) -> Result<Self, sqlx::Error> {
        [Self::Admin, Self::Bauherr, Self::ProductOwner]
            .into_iter()
            .find(|role| role.as_str() == text)
            .ok_or_else(|| sqlx::Error::Decode(format!("unknown role {text}").into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub email: String,
    #[sqlx(try_from = "String")]
    pub role: Role,
    pub github_login: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WorkspaceRef {
    pub id: i64,
    pub slug: String,
    pub name: String,
}

/// A signed-in account with the Workspaces it may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub account: Account,
    /// Live Workspaces: all for an Admin, the memberships otherwise, for a Product owner only those with
    /// an assignment.
    pub workspaces: Vec<WorkspaceRef>,
    /// The Workspace the `bauherr-ws` cookie names, else the first by name.
    pub current: Option<WorkspaceRef>,
}

/// Any signed-in account. Refusal: 401.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub account: Account,
}

/// A Product owner, Bauherr or Admin: the guard of the request area. Refusal: 404.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductOwner(pub Access);

/// A Bauherr or Admin. Refusal: 404.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bauherr(pub Access);

/// Refusal: 404.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admin(pub Access);

/// The bearer of an agent key, bound to one Workspace. Refusal: 401.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentKey {
    pub key_id: i64,
    pub workspace_id: i64,
    pub owner: Account,
}

async fn account(parts: &Parts, state: &AppState) -> Result<Account, ApiError> {
    let token = sessions::token(&parts.headers).ok_or(ApiError::Unauthorized)?;
    sessions::resolve(&state.pool, token, state.clock.now())
        .await?
        .ok_or(ApiError::Unauthorized)
}

async fn access_of(
    parts: &Parts,
    state: &AppState,
    allowed: fn(Role) -> bool,
) -> Result<Access, ApiError> {
    let account = account(parts, state).await?;
    if !allowed(account.role) {
        return Err(ApiError::NotFound);
    }
    let workspaces = access::workspaces_of(&state.pool, &account).await?;
    let current = access::current(&workspaces, cookies::read(&parts.headers, WORKSPACE_COOKIE));
    Ok(Access {
        account,
        workspaces,
        current,
    })
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, rest) = value.split_at_checked(6)?;
    let token = rest.trim_start();
    (scheme.eq_ignore_ascii_case("bearer") && token.len() < rest.len() && !token.is_empty())
        .then_some(token)
}

impl FromRequestParts<AppState> for Session {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let account = account(parts, state).await?;
        Ok(Self { account })
    }
}

impl FromRequestParts<AppState> for ProductOwner {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        Ok(Self(access_of(parts, state, |_| true).await?))
    }
}

impl FromRequestParts<AppState> for Bauherr {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        Ok(Self(access_of(parts, state, Role::is_bauherr).await?))
    }
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let admin = |role| role == Role::Admin;
        Ok(Self(access_of(parts, state, admin).await?))
    }
}

impl FromRequestParts<AppState> for AgentKey {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = bearer(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let key = keys::resolve_agent_key(&state.pool, token, state.clock.now())
            .await?
            .ok_or(ApiError::Unauthorized)?;
        if !keys::may_use(&state.pool, &key).await? {
            return Err(ApiError::Unauthorized);
        }
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn a_bearer_token_needs_the_scheme_and_a_space() {
        let cases = [
            ("Bearer bha_1", Some("bha_1")),
            ("bearer   bha_1", Some("bha_1")),
            ("Bearerbha_1", None),
            ("Bearer ", None),
            ("Basic bha_1", None),
            ("", None),
        ];
        for (header, token) in cases {
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, HeaderValue::from_static(header));
            assert_eq!(bearer(&headers), token, "{header}");
        }
    }
}
