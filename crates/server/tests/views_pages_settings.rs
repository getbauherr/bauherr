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
        assert_eq!(
            app.get(path).await.status,
            StatusCode::UNAUTHORIZED,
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
async fn the_api_key_page_lists_the_keys_of_the_account_and_whether_it_has_a_personal_one(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, bauherr, _) = sessions(&app, &world).await;

    let body = app.get_as(&bauherr, "/api/settings/api-key").await.json();
    assert_eq!(body["hasPersonalKey"], false);
    assert!(body["keys"].as_array().unwrap().is_empty());
    assert!(
        body["sessions"].as_array().unwrap().is_empty(),
        "sessions of the Admin are not the Bauherr's"
    );

    sqlx::query("INSERT INTO agent_keys (workspace_id, owner_id, label, prefix, key_hash) VALUES ($1, $2, 'laptop', 'bk_ab12', 'hash')")
        .bind(world.alpha.workspace)
        .bind(world.alpha.account)
        .execute(&app.pool)
        .await
        .unwrap();
    let own = app.get_as(&admin, "/api/settings/api-key").await.json();
    assert_eq!(own["keys"][0]["label"], "laptop");
    assert_eq!(own["keys"][0]["prefix"], "bk_ab12");
    let other = app.get_as(&bauherr, "/api/settings/api-key").await.json();
    assert!(
        other["keys"].as_array().unwrap().is_empty(),
        "keys are per account"
    );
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
async fn the_audit_lists_only_the_workspace_of_the_admin_newest_first(pool: PgPool) {
    use bauherr_server::settings::audit::{WORKSPACE_DELETE, WORKSPACE_RESTORE, touch};
    use serde_json::json;
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (admin, _, _) = sessions(&app, &world).await;
    let beta = format!("{}; bauherr-ws=beta", app.session(world.beta.account).await);
    let at = |minutes: i64| views_support::ago(minutes);
    let ws = world.alpha.workspace;
    touch(
        &app.pool,
        Some(ws),
        WORKSPACE_DELETE,
        "Rita Admin",
        at(30),
        &json!({}),
    )
    .await
    .unwrap();
    touch(
        &app.pool,
        Some(ws),
        WORKSPACE_RESTORE,
        "sam@example.com",
        at(10),
        &json!({}),
    )
    .await
    .unwrap();
    touch(
        &app.pool,
        Some(world.beta.workspace),
        WORKSPACE_DELETE,
        "Beta Admin",
        at(20),
        &json!({}),
    )
    .await
    .unwrap();

    let own = app.get_as(&admin, "/api/settings/audit").await.json();
    let kinds: Vec<_> = own
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["kind"].as_str().unwrap(),
                row["actor"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (WORKSPACE_RESTORE, "sam@example.com"),
            (WORKSPACE_DELETE, "Rita Admin")
        ]
    );
    assert!(own[0]["id"].as_i64().unwrap() > 0 && own[0]["at"].as_str().unwrap().ends_with('Z'));

    let theirs = app.get_as(&beta, "/api/settings/audit").await.json();
    let actors: Vec<_> = theirs
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["actor"].as_str().unwrap())
        .collect();
    assert_eq!(
        actors,
        ["Beta Admin"],
        "the second Admin reads the second Workspace"
    );

    let filtered = app
        .get_as(&admin, "/api/settings/audit?actor=RITA")
        .await
        .json();
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    let none = app
        .get_as(&admin, "/api/settings/audit?actor=nobody-at-all")
        .await
        .json();
    assert_eq!(none.as_array().unwrap().len(), 0);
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
async fn the_agent_sessions_show_their_state_newest_first_and_only_of_the_owner(pool: PgPool) {
    use bauherr_server::views::settings_pages::{IDLE_WINDOW_MS, SessionState, agent_sessions};
    use views_support::{agent_session, ago};
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let now = common::at(common::NOW);
    let set = |id: i64, connected: i64, seen: i64, closed: bool| {
        let pool = app.pool.clone();
        async move {
            sqlx::query(
                "UPDATE agent_sessions SET connected_at = $2, last_seen_at = $3, \
                   disconnected_at = CASE WHEN $4 THEN $3 END WHERE id = $1",
            )
            .bind(id)
            .bind(ago(connected))
            .bind(ago(seen))
            .bind(closed)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    let verifier = agent_session(&app.pool, &world.alpha, "ver-1", "verifier", 5).await;
    set(verifier, 90, 5, true).await;
    let reviewer = agent_session(&app.pool, &world.alpha, "rev-1", "reviewer", 1).await;
    set(reviewer, 120, 1, false).await;
    sqlx::query("UPDATE agent_sessions SET label = 'laptop' WHERE id = $1")
        .bind(reviewer)
        .execute(&app.pool)
        .await
        .unwrap();
    agent_session(&app.pool, &world.beta, "beta-1", "builder", 1).await;

    let rows = agent_sessions(&app.pool, world.alpha.workspace, world.alpha.account, now)
        .await
        .unwrap();
    let seen: Vec<_> = rows
        .iter()
        .map(|row| (row.role.as_str(), row.state))
        .collect();
    assert_eq!(
        seen,
        [
            ("builder", SessionState::Working),
            ("verifier", SessionState::Closed),
            ("reviewer", SessionState::Idle)
        ]
    );
    assert_eq!(rows[0].tickets.len(), 1);
    assert_eq!(rows[0].tickets[0].record_id, world.tickets.building);
    assert_eq!(rows[0].tickets[0].number, 4);
    assert_eq!(
        (
            rows[2].label.as_deref(),
            rows[2].key_label.as_str(),
            rows[2].tickets.len()
        ),
        (Some("laptop"), "", 0)
    );

    let later = now + chrono::TimeDelta::milliseconds(IDLE_WINDOW_MS + 1000);
    let silent = agent_sessions(&app.pool, world.alpha.workspace, world.alpha.account, later)
        .await
        .unwrap();
    assert_eq!(
        silent
            .iter()
            .find(|row| row.role == "reviewer")
            .unwrap()
            .state,
        SessionState::Silent
    );

    let none = |workspace, owner| agent_sessions(&app.pool, workspace, owner, now);
    assert!(
        none(world.beta.workspace, world.alpha.account)
            .await
            .unwrap()
            .is_empty(),
        "another Workspace"
    );
    assert!(
        none(world.alpha.workspace, world.bauherr)
            .await
            .unwrap()
            .is_empty(),
        "another person"
    );
    assert_eq!(
        none(world.beta.workspace, world.beta.account)
            .await
            .unwrap()
            .len(),
        1
    );

    let (admin, _, _) = sessions(&app, &world).await;
    let page = app.get_as(&admin, "/api/settings/api-key").await.json();
    let states: Vec<_> = page["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["working", "closed", "idle"]);
}
