#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use bauherr_core::events::Stage;
use bauherr_server::api::shell::{self, NoAgentHold, Sidebar, SidebarSource};
use bauherr_server::error::ApiError;
use bauherr_server::state::AppState;
use bauherr_server::views::holds::StageQueued;
use common::{Reply, TestApp, at, membership, workspace};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

struct Seeded {
    alpha: i64,
    beta: i64,
}

/// Workspaces Alpha, Beta and the archived Gone, named so that the order by name differs from the order
/// of creation.
async fn seed(pool: &PgPool) -> Seeded {
    let beta = workspace(pool, "beta").await;
    let alpha = workspace(pool, "alpha").await;
    let gone = workspace(pool, "gone").await;
    sqlx::query("UPDATE workspaces SET archived_at = $2, purge_at = $2 WHERE id = $1")
        .bind(gone)
        .bind(at("2026-12-19T10:00:00Z"))
        .execute(pool)
        .await
        .unwrap();
    Seeded { alpha, beta }
}

fn refs(reply: &Reply) -> (Vec<Value>, Value) {
    let me = reply.json();
    let slugs = me["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|workspace| workspace["slug"].clone())
        .collect();
    (slugs, me["current"]["slug"].clone())
}

#[sqlx::test]
async fn me_tells_the_shell_who_is_signed_in_and_where(pool: PgPool) {
    let app = TestApp::with_flags(
        pool,
        &[
            "--bauherr-version",
            "0.7.0",
            "--build-date",
            "2026-11-11T16:42:10Z",
        ],
    );
    let seeded = seed(&app.pool).await;
    let (admin, cookie) = app.signed_in("ada@example.com", "admin").await;
    sqlx::query("UPDATE accounts SET github_login = 'ada' WHERE id = $1")
        .bind(admin)
        .execute(&app.pool)
        .await
        .unwrap();

    let reply = app.get_as(&cookie, "/api/me").await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json(),
        json!({
            "id": admin,
            "email": "ada@example.com",
            "role": "admin",
            "admin": true,
            "productOwner": false,
            "githubLogin": "ada",
            "workspaces": [
                { "id": seeded.alpha, "slug": "alpha", "name": "alpha" },
                { "id": seeded.beta, "slug": "beta", "name": "beta" },
            ],
            "current": { "id": seeded.alpha, "slug": "alpha", "name": "alpha" },
            "waitingOnYou": 0,
            "holds": [],
            "version": "v0.7.0 · 2026-11-11",
            "publicUrl": "http://localhost:3000",
        })
    );
    assert_eq!(app.get("/api/me").await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn me_lists_the_workspaces_of_the_role_and_follows_the_cookie(pool: PgPool) {
    let app = TestApp::new(pool);
    let seeded = seed(&app.pool).await;
    let (member, bauherr) = app.signed_in("b@example.com", "bauherr").await;
    membership(&app.pool, member, seeded.beta, "workspace").await;
    let (owner, product_owner) = app.signed_in("po@example.com", "product-owner").await;
    membership(&app.pool, owner, seeded.beta, "products").await;
    let (_, lonely) = app.signed_in("new@example.com", "bauherr").await;
    let (_, admin) = app.signed_in("ada@example.com", "admin").await;

    let cases = [
        (
            &admin,
            "",
            vec![json!("alpha"), json!("beta")],
            json!("alpha"),
        ),
        (
            &admin,
            "; bauherr-ws=beta",
            vec![json!("alpha"), json!("beta")],
            json!("beta"),
        ),
        (
            &admin,
            "; bauherr-ws=gone",
            vec![json!("alpha"), json!("beta")],
            json!("alpha"),
        ),
        (&bauherr, "", vec![json!("beta")], json!("beta")),
        (
            &bauherr,
            "; bauherr-ws=alpha",
            vec![json!("beta")],
            json!("beta"),
        ),
        (&product_owner, "", vec![], json!("beta")),
        (&lonely, "", vec![], Value::Null),
    ];
    for (session, chosen, workspaces, current) in cases {
        let reply = app.get_as(&format!("{session}{chosen}"), "/api/me").await;
        assert_eq!(refs(&reply), (workspaces, current), "{session}{chosen}");
    }

    let me = app.get_as(&product_owner, "/api/me").await.json();
    assert_eq!(
        (
            &me["productOwner"],
            &me["admin"],
            &me["waitingOnYou"],
            &me["holds"]
        ),
        (&json!(true), &json!(false), &json!(0), &Value::Null)
    );
    let me = app.get_as(&lonely, "/api/me").await.json();
    assert_eq!(
        (&me["waitingOnYou"], &me["holds"]),
        (&json!(0), &Value::Null)
    );
}

struct Counted {
    asked: Mutex<Vec<i64>>,
}

#[async_trait]
impl SidebarSource for Counted {
    async fn sidebar(&self, _state: &AppState, workspace_id: i64) -> Result<Sidebar, ApiError> {
        self.asked.lock().unwrap().push(workspace_id);
        Ok(Sidebar {
            waiting_on_you: 4,
            holds: vec![NoAgentHold {
                role: "builder".to_owned(),
                queued: 2,
                by_stage: vec![StageQueued {
                    stage: Stage::Build,
                    queued: 2,
                }],
            }],
        })
    }
}

#[sqlx::test]
async fn me_counts_the_current_workspace_for_a_bauherr_and_nothing_for_a_product_owner(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let seeded = seed(&app.pool).await;
    let (member, bauherr) = app.signed_in("b@example.com", "bauherr").await;
    membership(&app.pool, member, seeded.beta, "workspace").await;
    let (owner, product_owner) = app.signed_in("po@example.com", "product-owner").await;
    membership(&app.pool, owner, seeded.beta, "products").await;
    let counted = Arc::new(Counted {
        asked: Mutex::default(),
    });
    let router = Router::new()
        .nest("/api", shell::routes(counted.clone()))
        .with_state(app.state.clone());
    let me = async |cookie: &str| {
        let request = Request::get("/api/me").header(COOKIE, cookie);
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        Reply::of(response).await.json()
    };

    let seen = me(&bauherr).await;
    assert_eq!(seen["waitingOnYou"], 4);
    assert_eq!(
        seen["holds"],
        json!([{
            "kind": "no-agent-connected",
            "role": "builder",
            "queued": 2,
            "byStage": [{ "stage": "build", "queued": 2 }],
        }])
    );
    let seen = me(&product_owner).await;
    assert_eq!(
        (&seen["waitingOnYou"], &seen["holds"]),
        (&json!(0), &Value::Null)
    );
    assert_eq!(*counted.asked.lock().unwrap(), [seeded.beta]);
}

#[sqlx::test]
async fn selecting_a_workspace_writes_the_cookie_only_for_one_the_bauherr_may_use(pool: PgPool) {
    let app = TestApp::with_flags(pool, &["--public-url", "https://bauherr.example.com"]);
    let seeded = seed(&app.pool).await;
    let (member, bauherr) = app.signed_in("b@example.com", "bauherr").await;
    membership(&app.pool, member, seeded.beta, "workspace").await;
    let (_, admin) = app.signed_in("ada@example.com", "admin").await;
    let select = async |cookie: &str, body: String| {
        let request = Request::post("/api/workspace/select")
            .header("origin", "https://bauherr.example.com")
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, cookie)
            .body(Body::from(body))
            .unwrap();
        let reply = app.send(request).await;
        let cookie = reply
            .headers
            .get(SET_COOKIE)
            .map(|value| value.to_str().unwrap().to_owned());
        (reply.status, cookie, reply.text())
    };
    let written = |slug: &str| {
        Some(format!(
            "bauherr-ws={slug}; Path=/; Max-Age=31536000; SameSite=Lax; Secure"
        ))
    };
    let slug = |slug: &str| json!({ "slug": slug }).to_string();

    let cases = [
        (&admin, slug("beta"), written("beta")),
        (&admin, slug("alpha"), written("alpha")),
        (&admin, slug("gone"), None),
        (&admin, slug("nowhere"), None),
        (&admin, "{}".to_owned(), None),
        (&admin, "not json".to_owned(), None),
        (&bauherr, slug("beta"), written("beta")),
        (&bauherr, slug("alpha"), None),
    ];
    for (session, body, cookie) in cases {
        assert_eq!(
            select(session, body.clone()).await,
            (StatusCode::NO_CONTENT, cookie, String::new()),
            "{body}"
        );
    }
}

#[sqlx::test]
async fn selecting_a_workspace_is_for_a_signed_in_bauherr_from_the_app_itself(pool: PgPool) {
    let app = TestApp::new(pool);
    let seeded = seed(&app.pool).await;
    let (owner, product_owner) = app.signed_in("po@example.com", "product-owner").await;
    membership(&app.pool, owner, seeded.beta, "products").await;
    let (_, admin) = app.signed_in("ada@example.com", "admin").await;
    let body = json!({ "slug": "beta" });

    let visitor = app.post("/api/workspace/select", &body).await;
    assert_eq!(visitor.status, StatusCode::UNAUTHORIZED);
    let refused = app
        .post_as(&product_owner, "/api/workspace/select", &body)
        .await;
    assert_eq!(
        (refused.status, refused.headers.get(SET_COOKIE)),
        (StatusCode::NOT_FOUND, None)
    );
    let foreign = Request::post("/api/workspace/select")
        .header("origin", "https://evil.example.com")
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, &admin)
        .body(Body::from(body.to_string()))
        .unwrap();
    let foreign = app.send(foreign).await;
    assert_eq!(
        (foreign.status, foreign.headers.get(SET_COOKIE)),
        (StatusCode::NOT_FOUND, None)
    );
}
