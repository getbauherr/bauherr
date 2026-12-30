//! `bauherr seed admin` on an empty database: the Admin signs in and sees the first Workspace.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use bauherr_server::config::Secret;
use bauherr_server::seed::{FirstAdmin, first_admin};
use bauherr_server::settings::Services;
use chrono::Utc;
use common::TestApp;
use serde_json::json;
use sqlx::PgPool;

const EMAIL: &str = "admin@example.com";

fn input(password: &str) -> FirstAdmin {
    FirstAdmin {
        email: EMAIL.to_owned(),
        password: Secret::new(password),
        github_token: Secret::new("dummy-token"),
        anthropic_key: Secret::new("dummy-key"),
    }
}

async fn seed(app: &TestApp, password: &str) -> i64 {
    let services = Services {
        pool: &app.pool,
        keys: &app.state.keys,
        gateway: &app.state.gateway,
        now: Utc::now(),
    };
    first_admin(&services, &input(password)).await.unwrap()
}

async fn rows(pool: &PgPool) -> Vec<i64> {
    let mut counts = Vec::new();
    for sql in [
        "SELECT count(*) FROM accounts WHERE role = 'admin'",
        "SELECT count(*) FROM workspaces WHERE slug = 'getbauherr'",
        "SELECT count(*) FROM memberships",
        "SELECT count(*) FROM connections",
        "SELECT count(*) FROM products",
        "SELECT count(*) FROM repositories",
        "SELECT count(*) FROM ticket_sources",
    ] {
        counts.push(sqlx::query_scalar(sql).fetch_one(pool).await.unwrap());
    }
    counts
}

async fn sign_in(app: &TestApp, password: &str) -> (StatusCode, String) {
    let body = json!({ "email": EMAIL, "password": password });
    let reply = app.post("/api/auth/login", &body).await;
    let cookie = reply
        .headers
        .get(SET_COOKIE)
        .map_or(String::new(), |value| {
            value
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned()
        });
    (reply.status, cookie)
}

#[sqlx::test]
async fn a_fresh_install_gets_its_admin_and_a_repeat_only_resets_the_password(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let workspace = seed(&app, "first password").await;
    assert_eq!(rows(&pool).await, [1, 1, 1, 2, 1, 1, 1]);
    let (status, cookie) = sign_in(&app, "first password").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let me = app.get_as(&cookie, "/api/me").await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text());
    assert!(me.text().contains("getbauherr"), "{}", me.text());

    assert_eq!(seed(&app, "second password").await, workspace);
    assert_eq!(rows(&pool).await, [1, 1, 1, 2, 1, 1, 1]);
    assert_eq!(
        sign_in(&app, "second password").await.0,
        StatusCode::NO_CONTENT
    );
    assert_ne!(
        sign_in(&app, "first password").await.0,
        StatusCode::NO_CONTENT
    );
}

#[test]
fn a_missing_variable_is_named_in_the_order_the_script_asked() {
    let all = [
        "ANTHROPIC_API_KEY",
        "BAUHERR_ADMIN_PASSWORD",
        "BAUHERR_ADMIN_EMAIL",
        "GITHUB_TOKEN",
    ];
    for (index, missing) in all.iter().enumerate() {
        let error = FirstAdmin::read(|name| all[..index].contains(&name).then(|| "x".to_owned()))
            .unwrap_err();
        assert_eq!(error.to_string(), format!("missing env {missing}"));
    }
}

#[test]
fn the_binary_parses_seed_and_both_of_its_forms_refuse_without_their_inputs() {
    for (args, says) in [
        (&["seed", "admin"][..], "missing env ANTHROPIC_API_KEY"),
        (
            &["seed", "--dir", "/nonexistent"][..],
            "No Bauherr install in /nonexistent",
        ),
    ] {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_bauherr"));
        let out = command
            .args(args)
            .env_clear()
            .env("DATABASE_URL", "postgres://unused")
            .output()
            .unwrap();
        assert!(!out.status.success());
        let shown = String::from_utf8_lossy(&out.stderr);
        assert!(shown.contains(says), "{args:?}: {shown}");
    }
}
