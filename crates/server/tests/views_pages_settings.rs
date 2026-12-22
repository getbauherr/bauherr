#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::Value;
use sqlx::PgPool;
use views_support::{Seeded, seed};

const ADMIN_ONLY: [&str; 5] = [
    "/api/settings/audit",
    "/api/settings/connections",
    "/api/settings/health",
    "/api/settings/models",
    "/api/settings/connections/1/repositories",
];
const BAUHERR_PAGES: [&str; 4] = [
    "/api/settings/api-key",
    "/api/settings/people",
    "/api/settings/products",
    "/api/settings/workspace",
];

async fn sessions(app: &TestApp, world: &Seeded) -> (String, String, String) {
    (
        app.session(world.alpha.account).await,
        app.session(world.bauherr).await,
        app.session(world.product_owner).await,
    )
}

#[sqlx::test]
async fn the_roles_decide_which_settings_pages_answer(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, bauherr, owner) = sessions(&app, &world).await;

    for path in BAUHERR_PAGES {
        assert_eq!(
            app.get_as(&admin, path).await.status,
            StatusCode::OK,
            "admin {path}"
        );
        assert_eq!(
            app.get_as(&bauherr, path).await.status,
            StatusCode::OK,
            "bauherr {path}"
        );
        let denied = app.get_as(&owner, path).await;
        assert_eq!(denied.status, StatusCode::NOT_FOUND, "owner {path}");
        assert!(denied.text().is_empty(), "{path}");
        let anonymous = app.get(path).await.status;
        assert!(
            anonymous == StatusCode::UNAUTHORIZED || anonymous == StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    for path in &ADMIN_ONLY[..4] {
        assert_eq!(
            app.get_as(&admin, path).await.status,
            StatusCode::OK,
            "admin {path}"
        );
        assert_eq!(
            app.get_as(&bauherr, path).await.status,
            StatusCode::NOT_FOUND,
            "bauherr {path}"
        );
        assert_eq!(
            app.get_as(&owner, path).await.status,
            StatusCode::NOT_FOUND,
            "owner {path}"
        );
    }
}

#[sqlx::test]
async fn the_repositories_of_a_connection_need_a_forge_connection_of_the_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, bauherr, _) = sessions(&app, &world).await;
    let path = |id: i64| format!("/api/settings/connections/{id}/repositories");

    let own = app.get_as(&admin, &path(world.alpha.connection)).await;
    assert_eq!(own.status, StatusCode::OK);
    assert_eq!(
        app.get_as(&admin, &path(world.beta.connection))
            .await
            .status,
        StatusCode::NOT_FOUND,
        "a Connection of another Workspace"
    );
    assert_eq!(
        app.get_as(&admin, &path(999_999)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get_as(&bauherr, &path(world.alpha.connection))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn the_api_key_page_lists_the_keys_and_sessions_of_the_account(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, bauherr, _) = sessions(&app, &world).await;

    let body = app.get_as(&bauherr, "/api/settings/api-key").await.json();
    assert_eq!(body["hasPersonalKey"], false);
    assert!(body["keys"].as_array().unwrap().is_empty());
    assert!(body["sessions"].is_array());
}

#[sqlx::test]
async fn people_are_scoped_by_role(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, bauherr, _) = sessions(&app, &world).await;
    let emails = |body: &Value| -> Vec<String> {
        body["people"]
            .as_array()
            .unwrap()
            .iter()
            .map(|person| person["email"].as_str().unwrap().to_owned())
            .collect()
    };

    let all = app.get_as(&admin, "/api/settings/people").await.json();
    let listed = emails(&all);
    assert!(
        listed.contains(&"beta@example.com".to_owned()),
        "an admin sees everyone"
    );
    assert!(listed.contains(&"owner@example.com".to_owned()));
    assert!(all["assignable"].is_array());

    let own = app.get_as(&bauherr, "/api/settings/people").await.json();
    let listed = emails(&own);
    assert!(listed.contains(&"owner@example.com".to_owned()));
    assert!(listed.contains(&"bauherr@example.com".to_owned()));
    assert!(
        !listed.contains(&"beta@example.com".to_owned()),
        "a member of the first Workspace never sees the second one's people"
    );
    assert_eq!(own["assignable"].as_array().unwrap().len(), 0);
    for person in own["people"].as_array().unwrap() {
        assert_eq!(person["oidcSubject"], "", "{person}");
    }
}

#[sqlx::test]
async fn products_and_workspace_answer_for_the_current_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, bauherr, _) = sessions(&app, &world).await;

    let products = app.get_as(&bauherr, "/api/settings/products").await.json();
    let text = products.to_string();
    assert!(text.contains("\"p\"") && text.contains("\"q\""), "{text}");

    let workspace = app.get_as(&bauherr, "/api/settings/workspace").await.json();
    assert!(workspace["settings"].is_object());
    assert_eq!(workspace["archived"].as_array().unwrap().len(), 0);
    assert!(workspace["restoreDays"].as_i64().unwrap() > 0);
}

#[sqlx::test]
async fn the_audit_lists_only_the_workspace_of_the_admin(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, _, _) = sessions(&app, &world).await;
    let beta = app.session(world.beta.account).await;

    let own = app.get_as(&admin, "/api/settings/audit").await.json();
    let theirs = app.get_as(&beta, "/api/settings/audit").await.json();
    assert!(own.is_array() && theirs.is_array());
    assert!(own.to_string().len() >= theirs.to_string().len());
    let filtered = app
        .get_as(&admin, "/api/settings/audit?actor=nobody-at-all")
        .await
        .json();
    assert_eq!(filtered.as_array().unwrap().len(), 0);
}

#[sqlx::test]
async fn health_and_models_answer_without_a_reachable_gateway(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, _, _) = sessions(&app, &world).await;

    let health = app.get_as(&admin, "/api/settings/health").await;
    assert_eq!(health.status, StatusCode::OK);
    let models = app.get_as(&admin, "/api/settings/models").await;
    assert_eq!(models.status, StatusCode::OK);
    let connections = app.get_as(&admin, "/api/settings/connections").await.json();
    assert!(connections.to_string().contains("github"));
}

#[sqlx::test]
async fn product_settings_belong_to_their_workspace(pool: PgPool) {
    use bauherr_server::views::product_settings::product_settings;
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut db = app.pool.acquire().await.unwrap();

    let own = product_settings(&mut db, world.alpha.workspace, world.alpha.product)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((own.id, own.slug.as_str()), (world.alpha.product, "p"));
    assert!(
        product_settings(&mut db, world.beta.workspace, world.alpha.product)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn the_agent_sessions_of_the_account_show_connected_agents(pool: PgPool) {
    use bauherr_server::views::settings_pages::agent_sessions;
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let now = common::at(common::NOW);

    let own = agent_sessions(&app.pool, world.alpha.workspace, world.alpha.account, now)
        .await
        .unwrap();
    let theirs = agent_sessions(&app.pool, world.beta.workspace, world.alpha.account, now)
        .await
        .unwrap();
    assert!(
        theirs.is_empty(),
        "sessions of another Workspace never show"
    );
    assert!(own.len() <= 20);
}
