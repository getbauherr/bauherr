#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::AUTHORIZATION;
use axum::routing::get;
use axum::{Json, Router};
use bauherr_server::api::extract::{Account, AgentKey};
use bauherr_server::auth::keys::{
    self, NO_KEY_FOR_PRODUCT_OWNER, NO_SUCH_AGENT_KEY, NOT_A_MEMBER, WORKSPACE_DELETED,
};
use bauherr_server::auth::{accounts, sha256_hex};
use bauherr_server::error::ApiError;
use chrono::TimeDelta;
use common::{Reply, TestApp, account, membership, workspace};
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;

async fn member(pool: &PgPool, name: &str, role: &str, workspace: Option<i64>) -> Account {
    let id = account(pool, &format!("{name}@example.com"), role).await;
    if let Some(workspace) = workspace {
        membership(pool, id, workspace, "workspace").await;
    }
    accounts::find(pool, id).await.unwrap().unwrap()
}

fn refusal<T>(result: Result<T, ApiError>) -> Option<(u16, String)> {
    result
        .err()
        .map(|error| (error.status().as_u16(), error.to_string()))
}

async fn archive(app: &TestApp, workspace: i64) {
    sqlx::query("UPDATE workspaces SET archived_at = $2 WHERE id = $1")
        .bind(workspace)
        .bind(app.state.clock.now())
        .execute(&app.pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn an_agent_key_is_shown_once_stored_as_its_hash_and_dies_when_revoked(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let acme = workspace(&pool, "acme").await;
    let ada = member(&pool, "ada", "bauherr", Some(acme)).await;
    let bob = member(&pool, "bob", "bauherr", Some(acme)).await;
    let now = app.state.clock.now();

    let first = keys::mint_agent_key(&pool, &ada, "  ci  ", acme, now)
        .await
        .unwrap();
    app.clock.advance(TimeDelta::seconds(1));
    let later = app.state.clock.now();
    let second = keys::mint_agent_key(&pool, &ada, " ", acme, later)
        .await
        .unwrap();

    assert!(first.starts_with("bha_") && first.len() == 68 && first != second);
    let stored: Vec<(String, String, String)> =
        sqlx::query_as("SELECT label, prefix, key_hash FROM agent_keys ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let expected = [("ci", &first), ("agent", &second)]
        .map(|(label, key)| (label.to_owned(), key[..8].to_owned(), sha256_hex(key)));
    assert_eq!(stored, expected);

    let resolved = keys::resolve_agent_key(&pool, &first, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((resolved.workspace_id, &resolved.owner), (acme, &ada));
    let listed = keys::list_agent_keys(&pool, ada.id, acme).await.unwrap();
    let seen: Vec<_> = listed
        .iter()
        .map(|key| (key.label.as_str(), key.last_used_at))
        .collect();
    assert_eq!(seen, [("agent", None), ("ci", Some(later))]);
    assert_eq!(
        keys::list_agent_keys(&pool, bob.id, acme)
            .await
            .unwrap()
            .len(),
        0
    );

    let foreign = keys::revoke_agent_key(&pool, bob.id, resolved.key_id, later).await;
    assert_eq!(refusal(foreign), Some((400, NO_SUCH_AGENT_KEY.to_owned())));
    keys::revoke_agent_key(&pool, ada.id, resolved.key_id, later)
        .await
        .unwrap();

    assert_eq!(
        keys::resolve_agent_key(&pool, &first, later).await.unwrap(),
        None
    );
    assert!(
        keys::resolve_agent_key(&pool, &second, later)
            .await
            .unwrap()
            .is_some()
    );
    let listed = keys::list_agent_keys(&pool, ada.id, acme).await.unwrap();
    assert_eq!(listed[1].revoked_at, Some(later));
}

#[sqlx::test]
async fn a_key_is_minted_only_for_a_live_workspace_of_the_owner(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let [acme, old] = [
        workspace(&pool, "acme").await,
        workspace(&pool, "old").await,
    ];
    archive(&app, old).await;
    let bauherr = member(&pool, "b", "bauherr", Some(acme)).await;
    membership(&pool, bauherr.id, old, "workspace").await;
    let outsider = member(&pool, "x", "bauherr", None).await;
    let admin = member(&pool, "a", "admin", None).await;
    let cases = [
        (&bauherr, acme, None),
        (&admin, acme, None),
        (&outsider, acme, Some(NOT_A_MEMBER)),
        (&bauherr, old, Some(WORKSPACE_DELETED)),
        (&admin, old, Some(WORKSPACE_DELETED)),
    ];
    for (owner, workspace, sentence) in cases {
        let minted =
            keys::mint_agent_key(&pool, owner, "ci", workspace, app.state.clock.now()).await;
        let expected = sentence.map(|sentence| (400, sentence.to_owned()));
        assert_eq!(refusal(minted), expected, "{} in {workspace}", owner.email);
    }
}

#[sqlx::test]
async fn a_bearer_key_works_while_its_owner_may_use_its_workspace(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let acme = workspace(&pool, "acme").await;
    let old = workspace(&pool, "old").await;
    let now = app.state.clock.now();
    let router = Router::new()
        .route(
            "/agent",
            get(|key: AgentKey| async move { Json(key.workspace_id) }),
        )
        .with_state(app.state.clone());
    let ask = |token: String| {
        let request = Request::get("/agent").header(AUTHORIZATION, token);
        let router = router.clone();
        async move {
            let request = request.body(Body::empty()).unwrap();
            let reply = Reply::of(router.oneshot(request).await.unwrap()).await;
            (reply.status.as_u16(), reply.text())
        }
    };
    let refused = (401, r#"{"error":"Sign in first."}"#.to_owned());

    let mut keys = Vec::new();
    for name in ["fine", "revoked", "locked", "left", "demoted", "archived"] {
        let home = if name == "archived" { old } else { acme };
        let owner = member(&pool, name, "bauherr", Some(home)).await;
        let key = keys::mint_agent_key(&pool, &owner, "ci", home, now)
            .await
            .unwrap();
        assert_eq!(
            ask(format!("Bearer {key}")).await,
            (200, home.to_string()),
            "{name}"
        );
        keys.push((name, owner.id, key));
    }
    for (name, owner, _) in keys.iter().map(|(name, owner, key)| (name, *owner, key)) {
        let change = match *name {
            "revoked" => sqlx::query("UPDATE agent_keys SET revoked_at = $2 WHERE owner_id = $1")
                .bind(owner)
                .bind(now),
            "locked" => sqlx::query("UPDATE accounts SET lock_until = $2 WHERE id = $1")
                .bind(owner)
                .bind(now + TimeDelta::minutes(10)),
            "left" => sqlx::query("DELETE FROM memberships WHERE account_id = $1").bind(owner),
            "demoted" => {
                sqlx::query("UPDATE accounts SET role = 'product-owner' WHERE id = $1").bind(owner)
            }
            "archived" => sqlx::query("UPDATE workspaces SET archived_at = $2 WHERE id = $1")
                .bind(old)
                .bind(now),
            _ => continue,
        };
        change.execute(&pool).await.unwrap();
    }

    for (name, _, key) in &keys {
        let expected = if *name == "fine" {
            (200, acme.to_string())
        } else {
            refused.clone()
        };
        assert_eq!(ask(format!("Bearer {key}")).await, expected, "{name}");
    }
    let fine = &keys[0].2;
    for header in [
        fine.clone(),
        format!("Basic {fine}"),
        "Bearer bha_unknown".to_owned(),
    ] {
        assert_eq!(ask(header.clone()).await, refused, "{header}");
    }
    assert_eq!(ask(format!("bearer  {fine}")).await.0, 200);

    app.clock.advance(TimeDelta::minutes(10));
    let locked = &keys[2].2;
    assert_eq!(ask(format!("Bearer {locked}")).await.0, 200);
}

#[sqlx::test]
async fn the_personal_key_is_shown_once_and_a_rotation_replaces_it(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let acme = workspace(&pool, "acme").await;
    let (ada, cookie) = app.signed_in("ada@example.com", "bauherr").await;
    membership(&pool, ada, acme, "workspace").await;
    let (bob, _) = app.signed_in("bob@example.com", "bauherr").await;
    let now = app.state.clock.now();
    let holder = async |key: &str| {
        let resolved = keys::resolve_api_key(&pool, key, app.state.clock.now())
            .await
            .unwrap();
        resolved.map(|(account, workspaces)| (account.id, workspaces))
    };
    let rotate = async || {
        let reply = app
            .post_as(&cookie, "/api/settings/api-key/rotate", &json!({}))
            .await;
        let state = reply.json();
        assert_eq!(
            (reply.status.as_u16(), &state["saved"]),
            (200, &json!(true))
        );
        state["notice"].as_str().unwrap().to_owned()
    };
    assert!(!keys::has_api_key(&pool, ada).await.unwrap());

    let first = rotate().await;
    assert_eq!(first.len(), 64);
    assert_eq!(holder(&first).await, Some((ada, vec![acme])));
    let stored: Option<String> =
        sqlx::query_scalar("SELECT api_key_hash FROM accounts WHERE id = $1")
            .bind(ada)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, Some(sha256_hex(&first)));

    let second = rotate().await;
    assert_ne!(first, second);
    assert_eq!(holder(&first).await, None);
    assert_eq!(holder(&second).await.map(|(id, _)| id), Some(ada));
    assert!(keys::has_api_key(&pool, ada).await.unwrap());
    assert!(!keys::has_api_key(&pool, bob).await.unwrap());

    sqlx::query("UPDATE accounts SET lock_until = $2 WHERE id = $1")
        .bind(ada)
        .bind(now + TimeDelta::minutes(10))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(holder(&second).await, None);
    app.clock.advance(TimeDelta::minutes(10));
    assert_eq!(holder(&second).await.map(|(id, _)| id), Some(ada));

    let reply = app
        .post_as(&cookie, "/api/settings/api-key/revoke", &json!({}))
        .await;
    assert_eq!(
        (reply.status.as_u16(), reply.json()),
        (200, json!({ "saved": true }))
    );
    assert_eq!(holder(&second).await, None);
    assert!(!keys::has_api_key(&pool, ada).await.unwrap());

    let owner = account(&pool, "po@example.com", "product-owner").await;
    let refused = keys::rotate_api_key(&pool, owner, now).await;
    assert_eq!(
        refusal(refused),
        Some((400, NO_KEY_FOR_PRODUCT_OWNER.to_owned()))
    );
}
