#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty
)]

mod common;
mod views_support;

use bauherr_server::views::insights_page::insights_page;
use bauherr_server::views::model_cost::load_model_cost;
use chrono::{Duration, NaiveDate};
use common::{NOW, TestApp, at, event};
use serde_json::json;
use sqlx::PgPool;
use views_support::{RunSpec, Seeded, Spec, ago, record, run, seed};

fn day_of(days: i64) -> NaiveDate {
    (at(NOW) - Duration::days(days)).date_naive()
}

struct Row {
    model: &'static str,
    connection: Option<&'static str>,
    ago: i64,
    requests: i32,
    failed: i32,
    cost: Option<f64>,
}

fn row(model: &'static str, ago: i64, requests: i32, cost: Option<f64>) -> Row {
    Row {
        model,
        connection: None,
        ago,
        requests,
        failed: 0,
        cost,
    }
}

async fn ticket(
    app: &TestApp,
    world: &common::World,
    number: i32,
    accepted_days_ago: Option<i64>,
    rows: Vec<Row>,
) {
    let id = record(&app.pool, world, Spec::new(number, "done", "nobody")).await;
    if let Some(days) = accepted_days_ago {
        event(
            &app.pool,
            world.workspace,
            id,
            at(NOW) - Duration::days(days),
            "result.accepted",
            "owner",
            &json!({}),
        )
        .await;
    }
    let run_id = run(
        &app.pool,
        world,
        id,
        RunSpec::new("build", "builder", "submitted", 10),
    )
    .await;
    for row in rows {
        sqlx::query(
            "INSERT INTO run_model_cost (workspace_id, run_id, model, connection, day, requests, failed, cost_micro_usd) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(world.workspace)
        .bind(run_id)
        .bind(row.model)
        .bind(row.connection)
        .bind(day_of(row.ago))
        .bind(row.requests)
        .bind(row.failed)
        .bind(row.cost.map(|usd| (usd * 1_000_000.0).round() as i64))
        .execute(&app.pool)
        .await
        .unwrap();
    }
}

async fn world_with_costs(app: &TestApp) -> Seeded {
    let world = seed(app).await;
    sqlx::query("DELETE FROM records WHERE id = $1")
        .bind(world.tickets.done)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO connections (workspace_id, name, kind, slug, provider) \
         VALUES ($1, 'OpenRouter team', 'llm-provider', 'openrouter', 'openai-compatible')",
    )
    .bind(world.alpha.workspace)
    .execute(&app.pool)
    .await
    .unwrap();
    let qwen = |ago, requests, cost| Row {
        connection: Some("openrouter"),
        ..row("qwen3-coder", ago, requests, cost)
    };
    let opus = |ago, requests, failed, cost| Row {
        failed,
        ..row("claude-opus-5-5", ago, requests, Some(cost))
    };
    ticket(
        app,
        &world.alpha,
        40,
        Some(2),
        vec![opus(2, 10, 1, 1.0), qwen(2, 5, Some(3.0))],
    )
    .await;
    ticket(
        app,
        &world.alpha,
        41,
        Some(20),
        vec![opus(20, 20, 3, 2.0), qwen(20, 4, None)],
    )
    .await;
    ticket(app, &world.alpha, 42, None, vec![opus(1, 10, 0, 1.0)]).await;
    ticket(
        app,
        &world.alpha,
        43,
        Some(100),
        vec![opus(100, 99, 0, 50.0)],
    )
    .await;
    ticket(
        app,
        &world.beta,
        44,
        Some(1),
        vec![row("other-workspace-model", 1, 1, Some(9.0))],
    )
    .await;
    world
}

async fn view(
    app: &TestApp,
    workspace: i64,
    product: Option<i64>,
    days: i64,
) -> bauherr_core::views::model_cost::ModelCostView {
    let mut db = app.pool.acquire().await.unwrap();
    load_model_cost(&mut db, workspace, product, days, at(NOW))
        .await
        .unwrap()
}

#[sqlx::test]
async fn each_model_shows_provider_runs_requests_failed_cost_and_cost_per_accepted_ticket(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = world_with_costs(&app).await;
    let ws = world.alpha.workspace;

    let week = view(&app, ws, None, 7).await;
    let flat: Vec<_> = week
        .rows
        .iter()
        .map(|r| {
            (
                r.model.as_str(),
                r.provider.as_str(),
                r.connection.as_deref(),
                r.runs,
                r.requests,
                r.failed,
                r.cost,
            )
        })
        .collect();
    assert_eq!(
        flat,
        [
            (
                "qwen3-coder",
                "openai-compatible",
                Some("OpenRouter team"),
                1,
                5,
                0,
                Some(3.0)
            ),
            ("claude-opus-5-5", "subscription", None, 2, 20, 1, Some(2.0)),
        ]
    );
    for days in [30, 90] {
        let wide = view(&app, ws, None, days).await;
        let opus = wide
            .rows
            .iter()
            .find(|r| r.model == "claude-opus-5-5")
            .unwrap();
        let qwen = wide.rows.iter().find(|r| r.model == "qwen3-coder").unwrap();
        assert_eq!(
            (opus.runs, opus.requests, opus.failed, opus.cost),
            (3, 40, 4, Some(4.0))
        );
        assert_eq!((opus.per_accepted, opus.unpriced), (Some(2.0), false));
        assert!((opus.failed_share.unwrap() - 0.1).abs() < 1e-9);
        assert_eq!(
            (qwen.runs, qwen.requests, qwen.failed, qwen.cost),
            (2, 9, 0, Some(3.0))
        );
        assert_eq!((qwen.per_accepted, qwen.unpriced), (Some(1.5), true));
    }
}

#[sqlx::test]
async fn the_kpis_the_daily_series_and_the_share_come_from_the_stored_rows(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = world_with_costs(&app).await;
    let month = view(&app, world.alpha.workspace, None, 30).await;
    assert_eq!(
        (
            month.total,
            month.accepted,
            month.per_accepted,
            month.requests
        ),
        (7.0, 2, Some(3.5), 49)
    );
    assert!((month.failed_share.unwrap() - 4.0 / 49.0).abs() < 1e-9);
    let top = month.top.as_ref().unwrap();
    assert_eq!((top.model.as_str(), top.cost), ("claude-opus-5-5", 4.0));
    assert!((top.share - 4.0 / 7.0).abs() < 1e-9);

    let opus = month
        .rows
        .iter()
        .find(|r| r.model == "claude-opus-5-5")
        .unwrap();
    assert_eq!(opus.series.len(), 31);
    assert_eq!(opus.series[opus.series.len() - 3], 1.0);
    assert_eq!(opus.series[opus.series.len() - 2], 1.0);
    assert_eq!(opus.series[opus.series.len() - 21], 2.0);
    assert_eq!(opus.series.iter().sum::<f64>(), 4.0);
    let shares: Vec<f64> = month.rows.iter().map(|r| r.share.unwrap()).collect();
    assert!((shares[0] - 4.0 / 7.0).abs() < 1e-9 && (shares[1] - 3.0 / 7.0).abs() < 1e-9);
    assert_eq!((month.unpriced_requests, month.has_unpriced), (4, true));
    assert_eq!(opus.unpriced_requests, 0);
    let qwen = month
        .rows
        .iter()
        .find(|r| r.model == "qwen3-coder")
        .unwrap();
    assert_eq!(qwen.unpriced_requests, 4);
}

#[sqlx::test]
async fn a_model_without_any_price_is_listed_without_a_share(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = world_with_costs(&app).await;
    ticket(
        &app,
        &world.alpha,
        45,
        None,
        vec![row("unpriced-only", 1, 50, None)],
    )
    .await;
    let month = view(&app, world.alpha.workspace, Some(world.alpha.product), 30).await;
    let only = month
        .rows
        .iter()
        .find(|r| r.model == "unpriced-only")
        .unwrap();
    assert_eq!(
        (only.cost, only.unpriced, only.unpriced_requests, only.share),
        (None, true, 50, None)
    );
    assert_eq!((month.unpriced_requests, month.total), (54, 7.0));
    assert_eq!(month.top.unwrap().model, "claude-opus-5-5");
}

#[sqlx::test]
async fn other_workspaces_and_old_rows_are_left_out_and_a_product_filters(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = world_with_costs(&app).await;
    let ws = world.alpha.workspace;
    assert_eq!(view(&app, ws, None, 90).await.total, 7.0);
    assert_eq!(
        view(&app, ws, Some(world.alpha.product), 30).await.total,
        7.0
    );
    assert!(
        view(&app, ws, Some(world.other_product), 30)
            .await
            .rows
            .is_empty()
    );
    assert!(view(&app, ws, Some(999_999), 30).await.rows.is_empty());
    let beta = view(&app, world.beta.workspace, None, 30).await;
    assert_eq!(beta.rows.len(), 1);
    assert_eq!(beta.rows[0].model, "other-workspace-model");

    let empty = view(&app, 999_999, None, 30).await;
    assert!(empty.rows.is_empty() && empty.top.is_none());
    assert_eq!(
        (empty.total, empty.accepted, empty.unpriced_requests),
        (0.0, 0, 0)
    );
    assert_eq!(
        (empty.per_accepted, empty.failed_share, empty.has_unpriced),
        (None, None, false)
    );
}

async fn accepted(
    app: &TestApp,
    world: &common::World,
    number: i32,
    actor: &str,
    actor_id: &str,
    days: i64,
    sent_back: Option<bool>,
) {
    let id = record(&app.pool, world, Spec::new(number, "done", "nobody")).await;
    let insert = |kind: &'static str, actor: String, actor_id: String, minutes: i64| {
        let (pool, ws) = (app.pool.clone(), world.workspace);
        async move {
            sqlx::query(
                "INSERT INTO events (workspace_id, record_id, type, actor, actor_id, data, created_at) \
                 VALUES ($1, $2, $3, $4, NULLIF($5, ''), \
                   CASE WHEN $3 = 'result.sent-back' THEN jsonb_build_object('note', 'again') ELSE '{}'::jsonb END, $6)",
            )
            .bind(ws)
            .bind(id)
            .bind(kind)
            .bind(actor)
            .bind(actor_id)
            .bind(ago(days * 24 * 60 + minutes))
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    if sent_back == Some(false) {
        insert("result.sent-back", "owner".to_owned(), String::new(), 10).await;
    }
    insert("result.accepted", actor.to_owned(), actor_id.to_owned(), 0).await;
    if sent_back == Some(true) {
        insert("result.sent-back", "owner".to_owned(), String::new(), -10).await;
    }
}

#[sqlx::test]
async fn the_factory_accepting_alone_counts_and_a_later_send_back_is_told(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    sqlx::query("DELETE FROM records WHERE id = $1")
        .bind(world.tickets.done)
        .execute(&app.pool)
        .await
        .unwrap();
    accepted(&app, &world.alpha, 50, "factory", "auto-accept", 1, None).await;
    accepted(
        &app,
        &world.alpha,
        51,
        "factory",
        "auto-accept",
        1,
        Some(true),
    )
    .await;
    accepted(
        &app,
        &world.alpha,
        52,
        "factory",
        "auto-accept",
        1,
        Some(false),
    )
    .await;
    accepted(&app, &world.alpha, 53, "owner", "u7", 1, None).await;
    accepted(&app, &world.alpha, 54, "owner", "u7", 1, Some(true)).await;
    accepted(&app, &world.alpha, 55, "factory", "auto-accept", 100, None).await;
    accepted(&app, &world.beta, 56, "factory", "auto-accept", 1, None).await;

    let page = |product| insights_page(&app.pool, world.alpha.workspace, product, 30, at(NOW));
    let view = page(None).await.unwrap();
    assert_eq!(
        (view.auto_accepted.total, view.auto_accepted.sent_back),
        (3, 1)
    );
    let other = page(Some(world.other_product)).await.unwrap();
    assert_eq!(other.auto_accepted.total, 0);
}

#[sqlx::test]
async fn cost_outside_runs_counts_only_the_days_in_range(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let page = |days| insights_page(&app.pool, ws, None, days, at(NOW));
    assert_eq!(page(7).await.unwrap().outside, None);

    let value = json!({
        "days": { day_of(0).to_string(): 1.5, day_of(20).to_string(): 4.0 },
        "measuredAt": NOW
    });
    sqlx::query("INSERT INTO instance_state (key, value) VALUES ($1, $2)")
        .bind(format!("cost-outside:{ws}"))
        .bind(value)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(page(7).await.unwrap().outside, Some(1.5));
    assert_eq!(page(30).await.unwrap().outside, Some(5.5));
    let beta = insights_page(&app.pool, world.beta.workspace, None, 30, at(NOW))
        .await
        .unwrap();
    assert_eq!(beta.outside, None);
}
