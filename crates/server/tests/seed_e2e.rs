//! `bauherr seed e2e` into an empty database, read back through the parsers, the API and the fake forge route.
#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use bauherr_core::events::parse_event;
use bauherr_core::record::schema::parse_record;
use bauherr_server::api;
use bauherr_server::config::{Config, Secret};
use bauherr_server::mirror::live::LiveNeighbours;
use bauherr_server::mirror::sync::sync_sources;
use bauherr_server::seed::{self, Login, fake};
use bauherr_server::state::AppState;
use clap::Parser;
use common::{Reply, TestApp};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const EMAIL: &str = "e2e@example.com";
const PASSWORD: &str = "correct horse battery staple";

fn login() -> Login {
    Login {
        email: EMAIL.to_owned(),
        password: Secret::new(PASSWORD),
        oidc_issuer: "http://localhost:4411".to_owned(),
    }
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn every_row_parses(pool: &PgPool) {
    let events: Vec<(i64, String, Value)> = sqlx::query_as("SELECT id, type, data FROM events")
        .fetch_all(pool)
        .await
        .unwrap();
    assert!(events.len() > 1000);
    for (id, kind, data) in events {
        if let Err(error) = parse_event(&kind, Some(&data)) {
            panic!("event {id} {kind}: {error}");
        }
    }
    let records: Vec<(i64, Value)> = sqlx::query_as("SELECT id, data FROM records")
        .fetch_all(pool)
        .await
        .unwrap();
    for (id, data) in records {
        if let Err(issues) = parse_record(&data) {
            panic!("record {id}: {issues:?}");
        }
    }
}

async fn ok(app: &TestApp, cookie: &str, path: &str) -> String {
    let reply = app.get_as(cookie, path).await;
    assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.text());
    reply.text()
}

async fn the_account_reads_the_seeded_pages(app: &TestApp) {
    let signed_in = app
        .post(
            "/api/auth/login",
            &json!({ "email": EMAIL, "password": PASSWORD }),
        )
        .await;
    assert_eq!(
        signed_in.status,
        StatusCode::NO_CONTENT,
        "{}",
        signed_in.text()
    );
    let session = signed_in.headers[SET_COOKIE].to_str().unwrap();
    let session = session.split(';').next().unwrap();
    for (slug, path, shows) in [
        ("tickets", "/api/board", "Result to read"),
        ("tickets", "/api/inbox", "Brief with a mockup"),
        ("insights", "/api/insights", "Insights App"),
        ("settingsco", "/api/settings/products", "Settings App"),
    ] {
        let cookie = format!("{session}; bauherr-ws={slug}");
        let page = ok(app, &cookie, path).await;
        assert!(page.contains(shows), "{path} lacks {shows}: {page}");
    }
    let cookie = format!("{session}; bauherr-ws=tickets");
    for title in ["Result to read", "Question to read", "Brief with a mockup"] {
        let id: i64 = sqlx::query_scalar(
            "SELECT r.id FROM records r JOIN mirror_items m
               ON m.workspace_id = r.workspace_id AND m.repo = r.source_repo AND m.number = r.source_number
             WHERE m.title = $1",
        )
        .bind(title)
        .fetch_one(&app.pool)
        .await
        .unwrap();
        let page = ok(app, &cookie, &format!("/api/tickets/{id}")).await;
        assert!(page.contains(title), "{title}");
    }
}

async fn verify_rounds_wait_on_the_owner(pool: &PgPool) {
    for title in ["Review rounds used up", "Tag filter keeps failing"] {
        let (waiting_on, reason, queued, last): (String, Option<String>, i64, Vec<String>) =
            sqlx::query_as(
                "SELECT r.waiting_on, r.card->>'reason',
                   (SELECT count(*) FROM stage_runs s WHERE s.record_id = r.id AND s.status = 'queued'),
                   (SELECT array_agg(type ORDER BY id) FROM
                     (SELECT id, type FROM events WHERE record_id = r.id ORDER BY id DESC LIMIT 2) e)
                 FROM records r JOIN mirror_items m
                   ON m.workspace_id = r.workspace_id AND m.repo = r.source_repo AND m.number = r.source_number
                 WHERE m.title = $1",
            )
            .bind(title)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(waiting_on, "owner", "{title}");
        assert_eq!(reason.as_deref(), Some("verify-rounds"), "{title}");
        assert_eq!(queued, 0, "{title}");
        assert_eq!(last, ["verify.changes", "question.asked"], "{title}");
    }
}

async fn the_fake_forge_holds_the_tickets_issues(pool: &PgPool) {
    fake::load(pool).await.unwrap();
    let issues: Vec<(String, i32)> = sqlx::query_as(
        "SELECT DISTINCT r.source_repo, r.source_number FROM records r JOIN mirror_items m
           ON m.workspace_id = r.workspace_id AND m.repo = r.source_repo AND m.number = r.source_number
         WHERE m.kind = 'issue' AND m.gone_at IS NULL",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(
        issues
            .iter()
            .any(|(repo, number)| repo == "acme/app" && *number > 1000)
    );
    let forge = fake::shared();
    let mut held = std::collections::HashMap::new();
    for (repo, number) in issues {
        let numbers = held.entry(repo.clone()).or_insert_with(|| {
            forge
                .issues(&repo)
                .iter()
                .map(|issue| issue.number)
                .collect::<std::collections::HashSet<_>>()
        });
        assert!(numbers.contains(&i64::from(number)), "{repo}#{number}");
    }
}

#[sqlx::test]
async fn the_seed_fills_an_empty_database_once(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let keys = app.state.keys.clone();
    seed::e2e(&pool, keys.clone(), &login()).await.unwrap();

    every_row_parses(&pool).await;
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM records r JOIN workspaces w ON w.id = r.workspace_id WHERE w.slug = 'bulk'"
        )
        .await,
        2806
    );
    for (slug, stage, waiting) in [
        ("factory", "brief", "owner"),
        ("factory", "done", "nobody"),
        ("tickets", "verify", "owner"),
        ("tickets", "intake", "reporter"),
        ("tickets", "verify", "author"),
    ] {
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM records r JOIN workspaces w ON w.id = r.workspace_id
             WHERE w.slug = $1 AND r.stage = $2 AND r.waiting_on = $3",
        )
        .bind(slug)
        .bind(stage)
        .bind(waiting)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(
            found > 0,
            "{slug} has no ticket in {stage} waiting on {waiting}"
        );
    }
    let linked: Option<String> =
        sqlx::query_scalar("SELECT oidc_subject FROM accounts WHERE email = 'po-oidc@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(linked.as_deref(), Some("http://localhost:4411|po-oidc"));
    the_account_reads_the_seeded_pages(&app).await;
    verify_rounds_wait_on_the_owner(&pool).await;
    the_fake_forge_holds_the_tickets_issues(&pool).await;

    let refused = seed::e2e(&pool, keys, &login()).await.unwrap_err();
    assert!(refused.to_string().contains("needs an empty database"));
}

fn faked_state(app: &TestApp) -> AppState {
    let config = Config::try_parse_from([
        "bauherr",
        "--database-url",
        "postgres://unused",
        "--secret-key",
        "s",
        "--encryption-key",
        "e",
        "--e2e-fake-forge",
    ])
    .unwrap()
    .normalized();
    AppState::live(config, app.pool.clone()).unwrap()
}

async fn forge_view(state: &AppState, query: &str) -> Reply {
    let request = Request::get(format!("/api/fake-forge{query}"))
        .header(COOKIE, "none=1")
        .body(Body::empty())
        .unwrap();
    Reply::of(api::router(state.clone()).oneshot(request).await.unwrap()).await
}

#[sqlx::test]
async fn an_issue_of_the_fake_forge_reaches_the_mirror_and_the_route(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let state = faked_state(&app);
    let workspace = common::workspace(&pool, "alpha").await;
    let product = common::product(&pool, workspace, "p").await;
    let connection = common::connection(&pool, workspace, "github").await;
    common::ticket_source(&pool, workspace, product, connection, "requests/app").await;
    let issue = fake::shared().create_issue_as(
        "requests/app",
        "fake",
        bauherr_forge::NewIssue {
            title: "Driven from the fake".to_owned(),
            body: "body".to_owned(),
            labels: Vec::new(),
        },
    );

    let neighbours = LiveNeighbours::new(state.clone());
    for _ in 0..3 {
        sync_sources(&neighbours.sync()).await.unwrap();
    }

    let mirrored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mirror_items WHERE repo = 'requests/app' AND title = $1",
    )
    .bind("Driven from the fake")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mirrored, 1);
    let listed = forge_view(&state, "?repo=requests/app").await.json();
    assert!(
        listed["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["title"] == "Driven from the fake")
    );
    assert!(listed["calls"].as_u64().unwrap() > 0);
    let relations = forge_view(
        &state,
        &format!("?repo=requests/app&number={}", issue.number),
    )
    .await;
    assert_eq!(relations.json(), json!({ "blockedBy": [] }));
    assert_eq!(
        forge_view(&state, "?repo=rel/app&number=1").await.json(),
        json!({ "blockedBy": ["3"], "parent": "2" })
    );
    assert_eq!(
        app.get("/api/fake-forge").await.status,
        StatusCode::NOT_FOUND
    );
}
