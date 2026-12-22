#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use async_trait::async_trait;
use axum::Extension;
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use axum::http::{Request, StatusCode};
use bauherr_core::readiness::{Change, CheckId};
use bauherr_server::api::settings::readiness::{ReadinessActions, Scope};
use bauherr_server::engine::{Engine, Outside};
use bauherr_server::error::ApiError;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use crate::common::{
    ORIGIN_URL, Reply, TestApp, account, assignment, membership, product, workspace,
};

/// Every write route of Settings: the path, and whether only an Admin may use it. Ids that name no row.
pub const WRITES: [(&str, bool); 35] = [
    ("/api/settings/profile/login", false),
    ("/api/settings/agent-keys", false),
    ("/api/settings/agent-keys/999999/revoke", false),
    ("/api/settings/workspace/general", true),
    ("/api/settings/workspace/models", true),
    ("/api/settings/workspace/key/rotate", true),
    ("/api/settings/workspace/delete", true),
    ("/api/settings/workspaces", true),
    ("/api/settings/workspaces/999999/restore", true),
    ("/api/settings/prices/refresh", true),
    ("/api/settings/connections", true),
    ("/api/settings/connections/999999/verify", true),
    ("/api/settings/connections/999999/webhook-secret", true),
    ("/api/settings/people/bauherren", true),
    ("/api/settings/people/product-owners", true),
    ("/api/settings/people/999999", true),
    ("/api/settings/people/999999/assignment", true),
    ("/api/settings/people/999999/role", true),
    ("/api/settings/people/999999/unlock", true),
    ("/api/settings/products", true),
    ("/api/settings/products/999999/repositories", true),
    ("/api/settings/products/999999/path-sets", true),
    ("/api/settings/products/999999/state", true),
    ("/api/settings/products/999999/executor", true),
    ("/api/settings/products/999999/release-mode", true),
    ("/api/settings/products/999999/intake", true),
    ("/api/settings/products/999999/gates", true),
    ("/api/settings/products/999999/proof", true),
    ("/api/settings/products/999999/forge-checks/copy", true),
    ("/api/settings/products/999999/readiness/fix", true),
    ("/api/settings/products/999999/readiness/check", true),
    ("/api/settings/products/999999/readiness/ticket", false),
    ("/api/settings/products/999999/alerts", true),
    ("/api/settings/products/999999/alerts/secret", true),
    ("/api/settings/remove", true),
];

/// One Workspace `acme` with an Admin, a Bauherr who is a member and a Product owner.
pub struct Desk {
    pub app: TestApp,
    pub pool: PgPool,
    pub workspace: i64,
    pub admin: i64,
    pub bauherr: i64,
    pub owner: i64,
    pub admin_cookie: String,
    pub bauherr_cookie: String,
    pub owner_cookie: String,
}

impl Desk {
    pub async fn seed(pool: PgPool) -> Self {
        Self::seed_with(pool, &["--prices-refresh", "0"]).await
    }

    pub async fn seed_with(pool: PgPool, flags: &[&str]) -> Self {
        let app = TestApp::with_flags(pool.clone(), flags);
        let workspace = workspace(&pool, "acme").await;
        let (admin, admin_cookie) = app.signed_in("admin@example.com", "admin").await;
        let (bauherr, bauherr_cookie) = app.signed_in("bauherr@example.com", "bauherr").await;
        let (owner, owner_cookie) = app.signed_in("owner@example.com", "product-owner").await;
        membership(&pool, admin, workspace, "workspace").await;
        membership(&pool, bauherr, workspace, "workspace").await;
        membership(&pool, owner, workspace, "products").await;
        Self {
            app,
            pool,
            workspace,
            admin,
            bauherr,
            owner,
            admin_cookie,
            bauherr_cookie,
            owner_cookie,
        }
    }

    pub async fn product(&self, slug: &str) -> i64 {
        product(&self.pool, self.workspace, slug).await
    }

    pub async fn assign(&self, product: i64) {
        assignment(&self.pool, self.owner, self.workspace, product).await;
    }

    /// The Admin posts a form; the answer is a `FormState` with status 200.
    pub async fn admin(&self, path: &str, body: Value) -> Value {
        state_of(&self.app.post_as(&self.admin_cookie, path, &body).await)
    }

    pub async fn bauherr(&self, path: &str, body: Value) -> Value {
        state_of(&self.app.post_as(&self.bauherr_cookie, path, &body).await)
    }

    /// A post of the Admin through a router that carries the engine the integrator wires.
    pub async fn admin_with_engine(&self, path: &str, body: Value) -> Value {
        state_of(
            &Reply::of(
                self.engine_router()
                    .oneshot(self.admin_request(path, &body))
                    .await
                    .unwrap(),
            )
            .await,
        )
    }

    pub fn engine_router(&self) -> axum::Router {
        let engine = Engine::new(&self.app.state, None, Arc::new(Nothing));
        self.app.router().layer(Extension(engine))
    }

    fn admin_request(&self, path: &str, body: &Value) -> Request<Body> {
        Request::post(path)
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, &self.admin_cookie)
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    /// A post of `cookie` through a router that carries the readiness area the integrator wires.
    pub async fn post_with_readiness(
        &self,
        cookie: &str,
        port: Arc<dyn ReadinessActions>,
        path: &str,
        body: Value,
    ) -> Value {
        let router = self.app.router().layer(Extension(port));
        let request = Request::post(path)
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, cookie)
            .body(Body::from(body.to_string()))
            .unwrap();
        state_of(&Reply::of(router.oneshot(request).await.unwrap()).await)
    }

    pub async fn account(&self, email: &str, role: &str) -> i64 {
        account(&self.pool, email, role).await
    }
}

pub fn state_of(reply: &Reply) -> Value {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()
}

/// `{saved: true}` and nothing else.
pub fn assert_saved(state: &Value) {
    assert_eq!(state, &json!({"saved": true}));
}

pub fn assert_error(state: &Value, sentence: &str) {
    assert_eq!(state, &json!({"error": sentence}));
}

pub fn assert_field(state: &Value, path: &str, message: &str) {
    assert_eq!(
        state,
        &json!({"error": "1 field needs attention", "fields": {path: message}})
    );
}

pub struct Nothing;

#[async_trait]
impl Outside for Nothing {}

/// A readiness area that proposes one change and records what it was asked.
pub struct StubReadiness {
    pub change: Change,
    pub errors: Vec<String>,
    pub opened: std::sync::Mutex<Vec<(i64, CheckId)>>,
}

impl StubReadiness {
    pub fn new(change: Change) -> Arc<Self> {
        Arc::new(Self {
            change,
            errors: Vec::new(),
            opened: std::sync::Mutex::default(),
        })
    }
}

impl StubReadiness {
    pub fn failing(change: Change, errors: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            change,
            errors: errors.iter().map(|error| (*error).to_owned()).collect(),
            opened: std::sync::Mutex::default(),
        })
    }
}

#[async_trait]
impl ReadinessActions for StubReadiness {
    async fn proposed_change(&self, _scope: Scope, _check: CheckId) -> Result<Change, ApiError> {
        Ok(self.change.clone())
    }

    async fn refresh(&self, _scope: Scope) -> Result<Vec<String>, ApiError> {
        Ok(self.errors.clone())
    }

    async fn open_ticket(&self, scope: Scope, _by: i64, check: CheckId) -> Result<(), ApiError> {
        self.opened.lock().unwrap().push((scope.product, check));
        Ok(())
    }
}
