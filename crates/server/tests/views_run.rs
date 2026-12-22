#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use bauherr_core::record::schema::SourceForge;
use bauherr_server::views::instruction_files::instruction_files_of;
use bauherr_server::views::model_cost::model_cost;
use bauherr_server::views::run::run_page;
use bauherr_server::views::sessions::agent_sessions;
use chrono::{DateTime, Utc};
use common::{NOW, TestApp, at};
use serde_json::{Value, json, to_value};
use sqlx::PgPool;
use views_support::{RunSpec, agent_session, ago, run, seed};

fn now() -> DateTime<Utc> {
    at(NOW)
}

async fn cost_row(
    app: &TestApp,
    workspace: i64,
    run: i64,
    model: &str,
    day: &str,
    requests: i32,
    micro: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO run_model_cost (workspace_id, run_id, model, day, requests, failed, cost_micro_usd) \
         VALUES ($1, $2, $3, $4::date, $5, 0, $6)",
    )
    .bind(workspace)
    .bind(run)
    .bind(model)
    .bind(day)
    .bind(requests)
    .bind(micro)
    .execute(&app.pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn a_claimed_run_is_working_until_ten_minutes_of_silence_then_stuck(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ws = world.alpha.workspace;
    let fresh = run(
        &app.pool,
        &world.alpha,
        world.tickets.parked,
        RunSpec::new("build", "builder", "claimed", 30).claimed_by("builder-1", 29, 3),
    )
    .await;
    let silent = run(
        &app.pool,
        &world.alpha,
        world.tickets.stuck,
        RunSpec::new("build", "builder", "claimed", 60).claimed_by("builder-1", 59, 11),
    )
    .await;
    let working = to_value(
        run_page(&mut conn, ws, fresh, false, now())
            .await
            .unwrap()
            .health,
    )
    .unwrap();
    assert_eq!(working["word"], "Working");
    let stuck = to_value(
        run_page(&mut conn, ws, silent, false, now())
            .await
            .unwrap()
            .health,
    )
    .unwrap();
    assert_eq!(stuck["word"], "Stuck");
}

#[sqlx::test]
async fn a_queued_run_offers_to_connect_until_a_session_of_its_role_is_live(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ws = world.alpha.workspace;
    let queued = to_value(run_page(&mut conn, ws, 1, false, now()).await.unwrap()).unwrap();
    assert_eq!(
        queued["health"]["word"], "Working",
        "a builder session is connected: {queued}"
    );

    let reviewer: i64 =
        sqlx::query_scalar("SELECT id FROM stage_runs WHERE record_id = $1 AND status = 'queued'")
            .bind(world.tickets.verifying)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    let waiting = to_value(
        run_page(&mut conn, ws, reviewer, false, now())
            .await
            .unwrap()
            .health,
    )
    .unwrap();
    assert_eq!(waiting["word"], "Waiting for a session");
    assert_eq!(waiting["action"], "connect");

    agent_session(&app.pool, &world.alpha, "stale-1", "reviewer", 11).await;
    let stale = to_value(
        run_page(&mut conn, ws, reviewer, false, now())
            .await
            .unwrap()
            .health,
    )
    .unwrap();
    assert_eq!(stale["action"], "connect", "a session seen 11 minutes ago");

    agent_session(&app.pool, &world.alpha, "reviewer-1", "reviewer", 1).await;
    let live = to_value(
        run_page(&mut conn, ws, reviewer, false, now())
            .await
            .unwrap()
            .health,
    )
    .unwrap();
    assert_eq!(live["action"], Value::Null);
}

#[sqlx::test]
async fn the_cost_of_a_run_shows_only_when_asked_and_a_foreign_run_is_missing(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ws = world.alpha.workspace;
    let priced = run(
        &app.pool,
        &world.alpha,
        world.tickets.done,
        RunSpec::new("build", "builder", "submitted", 600)
            .span(590, 500)
            .cost(1_500_000),
    )
    .await;
    let with = run_page(&mut conn, ws, priced, true, now()).await.unwrap();
    assert_eq!(with.cost_usd, Some(1.5));
    let without = run_page(&mut conn, ws, priced, false, now()).await.unwrap();
    assert_eq!(without.cost_usd, None);
    assert_eq!(with.ticket.record_id, world.tickets.done);
    assert_eq!(with.ticket.repo, "acme/app");
    assert_eq!(with.ticket.number, 6);
    let brief = run_page(&mut conn, ws, world.brief_run, false, now())
        .await
        .unwrap();
    assert_eq!(brief.pull_request, None, "a ticket without a pull request");
    let pull = run_page(&mut conn, ws, priced, false, now())
        .await
        .unwrap()
        .pull_request
        .unwrap();
    assert_eq!(pull.number, 50);
    assert_eq!(pull.forge, SourceForge::Github);
    assert!(pull.url.starts_with("https://"), "{}", pull.url);

    let beta_run = run(
        &app.pool,
        &world.beta,
        world.beta_ticket,
        RunSpec::new("build", "builder", "submitted", 100),
    )
    .await;
    assert!(
        run_page(&mut conn, ws, beta_run, false, now())
            .await
            .is_err()
    );
    assert!(
        run_page(&mut conn, ws, 999_999, false, now())
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn the_run_endpoint_names_the_ticket_and_stage_of_a_run_of_this_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, admin) = app.signed_in("admin@example.com", "admin").await;
    let cookie = format!("{admin}; bauherr-ws=alpha");
    let reply = app
        .get_as(&cookie, &format!("/api/runs/{}", world.brief_run))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json(),
        json!({ "recordId": world.tickets.brief_card, "stage": "brief" })
    );

    let beta_run = run(
        &app.pool,
        &world.beta,
        world.beta_ticket,
        RunSpec::new("build", "builder", "submitted", 100),
    )
    .await;
    for path in [
        format!("/api/runs/{beta_run}"),
        "/api/runs/999999".to_owned(),
        "/api/runs/x".to_owned(),
    ] {
        let miss = app.get_as(&cookie, &path).await;
        assert_eq!(miss.status, StatusCode::NOT_FOUND, "{path}");
        assert!(miss.body.is_empty());
    }
    let owner = app.session(world.product_owner).await;
    assert_eq!(
        app.get_as(&owner, &format!("/api/runs/{}", world.brief_run))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&format!("/api/runs/{}", world.brief_run))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn sessions_are_the_own_newest_ones_of_the_workspace_with_their_state(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let owner = world.alpha.account;
    agent_session(&app.pool, &world.alpha, "silent-1", "reviewer", 30).await;
    agent_session(&app.pool, &world.alpha, "idle-1", "reviewer", 1).await;
    let closed = agent_session(&app.pool, &world.alpha, "closed-1", "reviewer", 5).await;
    sqlx::query("UPDATE agent_sessions SET disconnected_at = $2 WHERE id = $1")
        .bind(closed)
        .bind(ago(3))
        .execute(&app.pool)
        .await
        .unwrap();
    agent_session(&app.pool, &world.beta, "beta-1", "builder", 1).await;

    let rows = agent_sessions(&app.pool, ws, owner, now()).await.unwrap();
    let states: Vec<(String, String)> = rows
        .iter()
        .map(|r| {
            (
                r.label.clone().unwrap_or_default(),
                to_value(r.state).unwrap().as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        states.contains(&("builder-1".to_owned(), "working".to_owned())),
        "{states:?}"
    );
    assert!(
        states.contains(&("silent-1".to_owned(), "silent".to_owned())),
        "{states:?}"
    );
    assert!(
        states.contains(&("closed-1".to_owned(), "closed".to_owned())),
        "{states:?}"
    );
    assert!(
        !states.iter().any(|(label, _)| label == "beta-1"),
        "another Workspace"
    );
    let connected: Vec<&str> = rows.iter().map(|r| r.connected_at.as_str()).collect();
    assert!(
        connected.windows(2).all(|w| w[0] >= w[1]),
        "newest first: {connected:?}"
    );
    let working = rows
        .iter()
        .find(|r| r.label.as_deref() == Some("builder-1"))
        .unwrap();
    assert_eq!(working.capacity, 2);
    assert!(!working.tickets.is_empty());
    let idle = rows
        .iter()
        .find(|r| r.label.as_deref() == Some("idle-1"))
        .unwrap();
    assert_eq!(to_value(idle.state).unwrap(), "idle");
    assert!(idle.tickets.is_empty());

    assert!(
        agent_sessions(&app.pool, ws, owner + 1000, now())
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn a_session_that_never_reported_falls_back_to_its_creation_time(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    sqlx::query(
        "INSERT INTO agent_sessions (workspace_id, public_id, owner_id, role, label, capacity) \
         VALUES ($1, 'fresh', $2, 'builder', 'fresh', 1)",
    )
    .bind(world.alpha.workspace)
    .bind(world.alpha.account)
    .execute(&app.pool)
    .await
    .unwrap();
    let later = now() + chrono::TimeDelta::seconds(5);
    let rows = agent_sessions(&app.pool, world.alpha.workspace, world.alpha.account, later)
        .await
        .unwrap();
    let fresh = rows
        .iter()
        .find(|r| r.label.as_deref() == Some("fresh"))
        .unwrap();
    assert!(!fresh.connected_at.is_empty());
    assert_eq!(fresh.connected_at, fresh.last_seen_at);
}

#[sqlx::test]
async fn the_model_cost_groups_per_model_within_the_window_and_the_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let t = world.tickets;
    let a = run(
        &app.pool,
        &world.alpha,
        t.done,
        RunSpec::new("build", "builder", "submitted", 600).span(590, 500),
    )
    .await;
    let b = run(
        &app.pool,
        &world.alpha,
        t.other_product,
        RunSpec::new("build", "builder", "submitted", 600).span(590, 500),
    )
    .await;
    let foreign = run(
        &app.pool,
        &world.beta,
        world.beta_ticket,
        RunSpec::new("build", "builder", "submitted", 600).span(590, 500),
    )
    .await;
    cost_row(
        &app,
        ws,
        a,
        "alpha-model",
        "2026-11-18",
        10,
        Some(2_000_000),
    )
    .await;
    cost_row(&app, ws, a, "alpha-model", "2026-11-19", 5, Some(1_000_000)).await;
    cost_row(&app, ws, a, "free-model", "2026-11-19", 4, None).await;
    cost_row(&app, ws, b, "other-model", "2026-11-19", 2, Some(500_000)).await;
    cost_row(&app, ws, a, "old-model", "2026-01-01", 9, Some(9_000_000)).await;
    cost_row(
        &app,
        world.beta.workspace,
        foreign,
        "beta-model",
        "2026-11-19",
        7,
        Some(7_000_000),
    )
    .await;
    let mut conn = app.pool.acquire().await.unwrap();

    let all = to_value(model_cost(&mut conn, ws, None, 14, now()).await.unwrap()).unwrap();
    let rows = all["rows"].as_array().unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r["model"].as_str().unwrap()).collect();
    assert!(
        names.contains(&"alpha-model")
            && names.contains(&"free-model")
            && names.contains(&"other-model"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"old-model") && !names.contains(&"beta-model"),
        "{names:?}"
    );
    let alpha = rows.iter().find(|r| r["model"] == "alpha-model").unwrap();
    assert_eq!(
        (alpha["requests"].clone(), alpha["cost"].clone()),
        (json!(15), json!(3.0))
    );
    let free = rows.iter().find(|r| r["model"] == "free-model").unwrap();
    assert_eq!(
        (free["unpriced"].clone(), free["share"].clone()),
        (json!(true), Value::Null)
    );
    assert_eq!(all["total"], 3.5);
    assert_eq!(all["hasUnpriced"], true);

    let one = to_value(
        model_cost(&mut conn, ws, Some(world.alpha.product), 14, now())
            .await
            .unwrap(),
    )
    .unwrap();
    let names: Vec<&str> = one["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["model"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"other-model"), "{names:?}");

    let empty = to_value(
        model_cost(&mut conn, ws, Some(world.beta.product), 14, now())
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(empty["rows"].as_array().unwrap().is_empty());
    assert_eq!(empty["total"], 0.0);
}

#[sqlx::test]
async fn instruction_files_show_how_each_file_reaches_the_agent(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let product = world.alpha.product;
    let files = [
        ("acme/app", "docs/CLAUDE.md", 10, 100),
        ("acme/app", "AGENTS.md", 250, 13_000),
        ("acme/app", "README.md", 5, 50),
        ("acme/lib", "CLAUDE.md", 5, 50),
    ];
    for (repo, path, lines, chars) in files {
        sqlx::query(
            "INSERT INTO repo_instruction_files (workspace_id, product_id, repo, path, lines, chars, commit, synced_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 'c', now())",
        )
        .bind(ws)
        .bind(product)
        .bind(repo)
        .bind(path)
        .bind(lines)
        .bind(chars)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    let mut conn = app.pool.acquire().await.unwrap();
    let view = to_value(instruction_files_of(&mut conn, ws, product).await.unwrap()).unwrap();
    let rows: Vec<(String, String, String)> = view["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["repo"].as_str().unwrap().to_owned(),
                f["path"].as_str().unwrap().to_owned(),
                f["reach"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "acme/app".to_owned(),
                "AGENTS.md".to_owned(),
                "handed".to_owned()
            ),
            (
                "acme/app".to_owned(),
                "README.md".to_owned(),
                "not-loaded".to_owned()
            ),
            (
                "acme/app".to_owned(),
                "docs/CLAUDE.md".to_owned(),
                "session".to_owned()
            ),
            (
                "acme/lib".to_owned(),
                "CLAUDE.md".to_owned(),
                "session".to_owned()
            ),
        ]
    );
    assert_eq!(view["files"][0]["warnings"], json!(["long", "cut"]));
    assert_eq!(view["multiRepo"], true);

    sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
        .bind(product)
        .execute(&app.pool)
        .await
        .unwrap();
    let runner = to_value(instruction_files_of(&mut conn, ws, product).await.unwrap()).unwrap();
    assert_eq!(runner["files"][2]["reach"], "not-loaded");

    let unknown = to_value(instruction_files_of(&mut conn, ws, 999_999).await.unwrap()).unwrap();
    assert_eq!(
        unknown,
        json!({ "read": false, "multiRepo": false, "files": [] })
    );
    let foreign = to_value(
        instruction_files_of(&mut conn, world.beta.workspace, product)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        foreign["files"],
        json!([]),
        "a Product of another Workspace is unknown"
    );
}

#[sqlx::test]
async fn a_run_names_its_parts_and_only_an_ended_build_run_writes_a_handoff(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ws = world.alpha.workspace;
    let reviewer: i64 =
        sqlx::query_scalar("SELECT id FROM stage_runs WHERE record_id = $1 AND status = 'queued'")
            .bind(world.tickets.verifying)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    let queued = run_page(&mut conn, ws, reviewer, false, now())
        .await
        .unwrap();
    let labels: Vec<&str> = queued.parts.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels, ["Stage skill", "Record", "Result schema"]);
    assert!(
        queued.parts[1].detail.starts_with("goal, "),
        "{}",
        queued.parts[1].detail
    );
    assert_eq!(queued.handoff, None);

    let built = run(
        &app.pool,
        &world.alpha,
        world.tickets.done,
        RunSpec::new("build", "builder", "submitted", 600).span(590, 500),
    )
    .await;
    sqlx::query(
        "UPDATE records SET data = jsonb_set(data, '{handoff}', '\"built p1\"') WHERE id = $1",
    )
    .bind(world.tickets.done)
    .execute(&app.pool)
    .await
    .unwrap();
    let ended = run_page(&mut conn, ws, built, false, now()).await.unwrap();
    assert_eq!(ended.handoff.as_deref(), Some("built p1"));
    let brief = run_page(&mut conn, ws, world.brief_run, false, now())
        .await
        .unwrap();
    assert_eq!(brief.handoff, None, "only a build run");
}

struct Usage(
    &'static str,
    Option<&'static str>,
    i64,
    i32,
    i32,
    Option<i64>,
);

async fn model_cost_ticket(
    app: &TestApp,
    world: &common::World,
    number: i32,
    accepted_days_ago: Option<i64>,
    usage: &[Usage],
) {
    let events = accepted_days_ago
        .map(|days| {
            vec![views_support::ev(
                days * views_support::DAY,
                "result.accepted",
            )]
        })
        .unwrap_or_default();
    let id = views_support::record(
        &app.pool,
        world,
        views_support::Spec::new(number, "done", "nobody").events(events),
    )
    .await;
    let run = run(
        &app.pool,
        world,
        id,
        RunSpec::new("build", "builder", "submitted", 600),
    )
    .await;
    for Usage(model, connection, days_ago, requests, failed, micro) in usage {
        sqlx::query(
            "INSERT INTO run_model_cost (workspace_id, run_id, model, connection, day, requests, failed, \
               cost_micro_usd) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(world.workspace)
        .bind(run)
        .bind(model)
        .bind(connection)
        .bind(now().date_naive() - chrono::TimeDelta::days(*days_ago))
        .bind(requests)
        .bind(failed)
        .bind(micro)
        .execute(&app.pool)
        .await
        .unwrap();
    }
}

#[sqlx::test]
async fn the_model_cost_follows_the_figures_of_the_reference_scenario(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    sqlx::query(
        "INSERT INTO connections (workspace_id, name, kind, slug, provider) \
         VALUES ($1, 'OpenRouter team', 'llm-provider', 'openrouter', 'openai-compatible')",
    )
    .bind(ws)
    .execute(&app.pool)
    .await
    .unwrap();
    let opus = "claude-opus-5-5";
    let qwen = "qwen3-coder";
    let m = |dollars: i64| Some(dollars * 1_000_000);
    model_cost_ticket(
        &app,
        &world.alpha,
        30,
        Some(2),
        &[
            Usage(opus, None, 2, 10, 1, m(1)),
            Usage(qwen, Some("openrouter"), 2, 5, 0, m(3)),
        ],
    )
    .await;
    model_cost_ticket(
        &app,
        &world.alpha,
        31,
        Some(20),
        &[
            Usage(opus, None, 20, 20, 3, m(2)),
            Usage(qwen, Some("openrouter"), 20, 4, 0, None),
        ],
    )
    .await;
    model_cost_ticket(
        &app,
        &world.alpha,
        32,
        None,
        &[Usage(opus, None, 1, 10, 0, m(1))],
    )
    .await;
    model_cost_ticket(
        &app,
        &world.alpha,
        33,
        Some(100),
        &[Usage(opus, None, 100, 99, 0, m(50))],
    )
    .await;
    model_cost_ticket(
        &app,
        &world.beta,
        34,
        Some(1),
        &[Usage("other-workspace-model", None, 1, 1, 0, m(9))],
    )
    .await;
    let mut conn = app.pool.acquire().await.unwrap();

    let week = to_value(model_cost(&mut conn, ws, None, 7, now()).await.unwrap()).unwrap();
    let flat: Vec<Value> = week["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            json!([
                r["model"],
                r["provider"],
                r["connection"],
                r["runs"],
                r["requests"],
                r["failed"],
                r["cost"]
            ])
        })
        .collect();
    assert_eq!(
        flat,
        [
            json!([qwen, "openai-compatible", "OpenRouter team", 1, 5, 0, 3.0]),
            json!([opus, "subscription", null, 2, 20, 1, 2.0]),
        ]
    );
    for days in [30, 90] {
        let wide = to_value(model_cost(&mut conn, ws, None, days, now()).await.unwrap()).unwrap();
        let find = |name: &str| {
            wide["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["model"] == name)
                .unwrap()
                .clone()
        };
        let (o, q) = (find(opus), find(qwen));
        assert_eq!(
            (
                &o["runs"],
                &o["requests"],
                &o["failed"],
                &o["cost"],
                &o["perAccepted"],
                &o["unpriced"]
            ),
            (
                &json!(3),
                &json!(40),
                &json!(4),
                &json!(4.0),
                &json!(2.0),
                &json!(false)
            )
        );
        assert!((o["failedShare"].as_f64().unwrap() - 0.1).abs() < 1e-9);
        assert_eq!(
            (
                &q["runs"],
                &q["requests"],
                &q["failed"],
                &q["cost"],
                &q["perAccepted"],
                &q["unpriced"]
            ),
            (
                &json!(2),
                &json!(9),
                &json!(0),
                &json!(3.0),
                &json!(1.5),
                &json!(true)
            )
        );
    }

    let month = to_value(model_cost(&mut conn, ws, None, 30, now()).await.unwrap()).unwrap();
    assert_eq!(
        (
            &month["total"],
            &month["accepted"],
            &month["perAccepted"],
            &month["requests"]
        ),
        (&json!(7.0), &json!(3), &json!(7.0 / 3.0), &json!(49))
    );
    assert!((month["failedShare"].as_f64().unwrap() - 4.0 / 49.0).abs() < 1e-9);
    assert_eq!(
        (&month["top"]["model"], &month["top"]["cost"]),
        (&json!(opus), &json!(4.0))
    );
    assert!((month["top"]["share"].as_f64().unwrap() - 4.0 / 7.0).abs() < 1e-9);
    let rows = month["rows"].as_array().unwrap();
    let series: Vec<f64> = rows.iter().find(|r| r["model"] == opus).unwrap()["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(series.len(), 31);
    assert_eq!(
        (
            series[series.len() - 3],
            series[series.len() - 2],
            series[series.len() - 21]
        ),
        (1.0, 1.0, 2.0)
    );
    assert_eq!(series.iter().sum::<f64>(), 4.0);
    let shares: Vec<f64> = rows.iter().map(|r| r["share"].as_f64().unwrap()).collect();
    assert!((shares[0] - 4.0 / 7.0).abs() < 1e-9 && (shares[1] - 3.0 / 7.0).abs() < 1e-9);
    assert_eq!(
        (&month["unpricedRequests"], &month["hasUnpriced"]),
        (&json!(4), &json!(true))
    );
}
