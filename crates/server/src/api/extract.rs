use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Admin,
    Bauherr,
    ProductOwner,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub email: String,
    pub role: Role,
    pub github_login: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

impl FromRequestParts<AppState> for Session {
    type Rejection = ApiError;

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "refuses until auth reads the credential"
    )]
    async fn from_request_parts(_parts: &mut Parts, _state: &AppState) -> Result<Self, ApiError> {
        Err(ApiError::Unauthorized)
    }
}

impl FromRequestParts<AppState> for ProductOwner {
    type Rejection = ApiError;

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "refuses until auth reads the credential"
    )]
    async fn from_request_parts(_parts: &mut Parts, _state: &AppState) -> Result<Self, ApiError> {
        Err(ApiError::NotFound)
    }
}

impl FromRequestParts<AppState> for Bauherr {
    type Rejection = ApiError;

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "refuses until auth reads the credential"
    )]
    async fn from_request_parts(_parts: &mut Parts, _state: &AppState) -> Result<Self, ApiError> {
        Err(ApiError::NotFound)
    }
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "refuses until auth reads the credential"
    )]
    async fn from_request_parts(_parts: &mut Parts, _state: &AppState) -> Result<Self, ApiError> {
        Err(ApiError::NotFound)
    }
}

impl FromRequestParts<AppState> for AgentKey {
    type Rejection = ApiError;

    #[expect(
        clippy::unused_async_trait_impl,
        reason = "refuses until auth reads the credential"
    )]
    async fn from_request_parts(_parts: &mut Parts, _state: &AppState) -> Result<Self, ApiError> {
        Err(ApiError::Unauthorized)
    }
}
