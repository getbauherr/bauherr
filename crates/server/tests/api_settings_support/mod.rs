#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::{Reply, TestApp, account, assignment, membership, product, workspace};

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
