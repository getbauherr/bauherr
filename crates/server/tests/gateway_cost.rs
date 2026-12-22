#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod gateway_support;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;
use bauherr_server::gateway::GatewayError;
use bauherr_server::gateway::cost_store::{
    Attribution, CostRun, Measured, ModelMeasure, RunLink, measure_outside_runs, measure_runs,
    outside_cost,
};
use bauherr_server::gateway::usage::{GatewayRequest, RequestLog, RequestQuery};
use chrono::{DateTime, TimeDelta, Utc};
use gateway_support::{gateway, workspace};
use sqlx::PgPool;

const SESSION: &str = "cd5bf185-80de-4e54-b55d-5ff31f901fea";

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-20T12:00:00Z")
        .unwrap()
        .to_utc()
}

fn ago(minutes: i64) -> DateTime<Utc> {
    now() - TimeDelta::minutes(minutes)
}

struct Request {
    user: &'static str,
    request: GatewayRequest,
}

fn request(user: &'static str, at: DateTime<Utc>, cost: Option<f64>, model: &str) -> Request {
    Request {
        user,
        request: GatewayRequest {
            at,
            cost,
            input_tokens: 100,
            output_tokens: 20,
            session: Some(SESSION.to_owned()),
            run: None,
            model: Some(model.to_owned()),
            failed: false,
        },
    }
}

#[derive(Default)]
struct Log {
    requests: Vec<Request>,
    queries: Mutex<Vec<RequestQuery>>,
}

#[async_trait]
impl RequestLog for Log {
    async fn requests(&self, query: &RequestQuery) -> Result<Vec<GatewayRequest>, GatewayError> {
        self.queries.lock().unwrap().push(query.clone());
        Ok(self
            .requests
            .iter()
            .filter(|r| r.user == query.user && (query.from..=query.to).contains(&r.request.at))
            .filter(|r| {
                r.request
                    .session
                    .as_ref()
                    .is_some_and(|s| query.sessions.contains(s))
                    || r.request
                        .run
                        .as_ref()
                        .is_some_and(|run| query.runs.contains(run))
            })
            .map(|r| r.request.clone())
            .collect())
    }
}

/// Gives each request to the run that holds its session at that moment, or to the Runner run it names.
struct FirstHolder;

impl Attribution for FirstHolder {
    fn attribute(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> HashMap<i64, Measured> {
        let mut out: HashMap<i64, Measured> = HashMap::new();
        for request in requests {
            let holder = runs.iter().find(|run| match &run.link {
                RunLink::Run => request.run.as_deref() == Some(run.id.to_string().as_str()),
                RunLink::Session(s) => {
                    request.session.as_deref() == Some(s)
                        && run.claimed_at <= request.at
                        && request.at < run.ended_at
                }
            });
            let Some(run) = holder else { continue };
            let (model, connection) = match request
                .model
                .as_deref()
                .unwrap_or("unknown")
                .split_once("ws-alpha/")
            {
                Some((_, rest)) => rest
                    .split_once('/')
                    .map_or((rest, None), |(c, m)| (m, Some(c))),
                None => (
                    request
                        .model
                        .as_deref()
                        .unwrap_or("unknown")
                        .trim_start_matches("sub/"),
                    None,
                ),
            };
            let measured = out.entry(run.id).or_insert(Measured {
                cost_usd: Some(0.0),
                input_tokens: 0.0,
                output_tokens: 0.0,
                models: vec![],
            });
            measured.cost_usd = measured.cost_usd.zip(request.cost).map(|(a, b)| a + b);
            measured.input_tokens += 100.0;
            measured.output_tokens += 20.0;
            let slot = measured
                .models
                .iter()
                .position(|m| m.model == model && m.connection.as_deref() == connection);
            let slot = slot.unwrap_or_else(|| {
                measured.models.push(ModelMeasure {
                    model: model.to_owned(),
                    connection: connection.map(str::to_owned),
                    requests: 0.0,
                    failed: 0.0,
                    cost_usd: Some(0.0),
                    input_tokens: 0.0,
                    output_tokens: 0.0,
                });
                measured.models.len() - 1
            });
            let row = &mut measured.models[slot];
            row.requests += 1.0;
            row.failed += f64::from(u8::from(request.failed));
            row.cost_usd = row.cost_usd.zip(request.cost).map(|(a, b)| a + b);
        }
        out
    }

    fn outside_runs(&self, runs: &[CostRun], requests: &[GatewayRequest]) -> BTreeMap<String, f64> {
        let mut days = BTreeMap::new();
        for request in requests {
            let held = runs.iter().any(|run| {
                matches!(&run.link, RunLink::Session(s) if request.session.as_deref() == Some(s))
                    && run.claimed_at <= request.at
                    && request.at < run.ended_at
            });
            if let (false, Some(cost)) = (held, request.cost) {
                *days
                    .entry(request.at.date_naive().to_string())
                    .or_insert(0.0) += cost;
            }
        }
        days
    }
}

struct Canned(HashMap<i64, Measured>);

impl Attribution for Canned {
    fn attribute(&self, _: &[CostRun], _: &[GatewayRequest]) -> HashMap<i64, Measured> {
        self.0.clone()
    }

    fn outside_runs(&self, _: &[CostRun], _: &[GatewayRequest]) -> BTreeMap<String, f64> {
        BTreeMap::new()
    }
}

struct Seed {
    workspace: i64,
    record: i64,
}

async fn seed(pool: &PgPool, slug: &str) -> Seed {
    let workspace = workspace(pool, slug).await;
    let product: i64 = sqlx::query_scalar(
        "INSERT INTO products (workspace_id, name, slug) VALUES ($1, 'p', 'p') RETURNING id",
    )
    .bind(workspace)
    .fetch_one(pool)
    .await
    .unwrap();
    let record = sqlx::query_scalar(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on, data)
         VALUES ($1, $2, 'github', 'acme/app', 1, 'build', 'agents', '{}') RETURNING id",
    )
    .bind(workspace)
    .bind(product)
    .fetch_one(pool)
    .await
    .unwrap();
    Seed { workspace, record }
}

async fn run(
    pool: &PgPool,
    s: &Seed,
    session: Option<&str>,
    leased_by: &str,
    started: i64,
    ended: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint, leased_by, client_session,
            started_at, finished_at) VALUES ($1, $2, 'build', 'builder', 'released', 'fp', $3, $4, $5, $6) RETURNING id",
    )
    .bind(s.workspace)
    .bind(s.record)
    .bind(leased_by)
    .bind(session)
    .bind(ago(started))
    .bind(ago(ended))
    .fetch_one(pool)
    .await
    .unwrap()
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Stored {
    cost_micro_usd: Option<i64>,
    cost_source: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    measured: bool,
}

async fn stored(pool: &PgPool, run: i64) -> Stored {
    sqlx::query_as(
        "SELECT cost_micro_usd, cost_source, input_tokens, output_tokens, cost_measured_at IS NOT NULL AS measured
         FROM stage_runs WHERE id = $1",
    )
    .bind(run)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn model_rows(
    pool: &PgPool,
    run: i64,
) -> Vec<(String, Option<String>, i32, i32, Option<i64>, String)> {
    sqlx::query_as(
        "SELECT model, connection, requests, failed, cost_micro_usd, day::text FROM run_model_cost
         WHERE run_id = $1 ORDER BY model",
    )
    .bind(run)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn a_run_gets_the_cost_of_its_session_between_claim_and_end(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    seed(&pool, "beta").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let log = Log {
        requests: vec![
            request(
                "workspace-alpha",
                ago(50),
                Some(0.5),
                "sub/claude-sonnet-5-5",
            ),
            request(
                "workspace-alpha",
                ago(40),
                Some(0.25),
                "sub/claude-sonnet-5-5",
            ),
            request(
                "workspace-alpha",
                ago(20),
                Some(9.0),
                "sub/claude-sonnet-5-5",
            ),
            request(
                "workspace-beta",
                ago(45),
                Some(9.0),
                "sub/claude-sonnet-5-5",
            ),
        ],
        ..Log::default()
    };

    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, now())
            .await
            .unwrap(),
        1
    );

    assert_eq!(
        stored(&pool, id).await,
        Stored {
            cost_micro_usd: Some(750_000),
            cost_source: Some("gateway".to_owned()),
            input_tokens: Some(200),
            output_tokens: Some(40),
            measured: true,
        }
    );
    let queries = log.queries.lock().unwrap();
    assert_eq!(queries.len(), 1);
    assert_eq!(
        (
            queries[0].user.as_str(),
            queries[0].sessions.clone(),
            queries[0].runs.len(),
            queries[0].from,
            queries[0].to
        ),
        (
            "workspace-alpha",
            vec![SESSION.to_owned()],
            0,
            ago(60),
            ago(30)
        )
    );
}

#[sqlx::test]
async fn the_model_rows_replace_the_old_ones_and_add_up_to_the_run(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let mut failed = request(
        "workspace-alpha",
        ago(45),
        Some(0.25),
        "sub/claude-sonnet-5-5",
    );
    failed.request.failed = true;
    let log = Log {
        requests: vec![
            request(
                "workspace-alpha",
                ago(50),
                Some(0.5),
                "sub/claude-sonnet-5-5",
            ),
            failed,
            request(
                "workspace-alpha",
                ago(40),
                Some(1.0),
                "ws-alpha/openrouter/qwen3-coder",
            ),
        ],
        ..Log::default()
    };

    measure_runs(&pool, &log, &FirstHolder, now())
        .await
        .unwrap();

    let rows = model_rows(&pool, id).await;
    assert_eq!(
        rows,
        [
            (
                "claude-sonnet-5-5".to_owned(),
                None,
                2,
                1,
                Some(750_000),
                "2026-11-20".to_owned()
            ),
            (
                "qwen3-coder".to_owned(),
                Some("openrouter".to_owned()),
                1,
                0,
                Some(1_000_000),
                "2026-11-20".to_owned()
            ),
        ]
    );
    let total: i64 = rows.iter().filter_map(|r| r.4).sum();
    assert_eq!(Some(total), stored(&pool, id).await.cost_micro_usd);

    let later = now() + TimeDelta::hours(2);
    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, later)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        model_rows(&pool, id).await,
        rows,
        "measuring again replaces rows, never doubles them"
    );
}

#[sqlx::test]
async fn an_unpriced_request_leaves_the_cost_unmeasured_but_counts_the_tokens(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let log = Log {
        requests: vec![
            request(
                "workspace-alpha",
                ago(50),
                Some(0.5),
                "sub/claude-sonnet-5-5",
            ),
            request("workspace-alpha", ago(45), None, "greenpt-large"),
        ],
        ..Log::default()
    };

    measure_runs(&pool, &log, &FirstHolder, now())
        .await
        .unwrap();

    let run = stored(&pool, id).await;
    assert_eq!(
        (run.cost_micro_usd, run.cost_source, run.input_tokens),
        (None, None, Some(200))
    );
    let rows = model_rows(&pool, id).await;
    assert_eq!(
        rows.iter().map(|r| (r.0.as_str(), r.4)).collect::<Vec<_>>(),
        [
            ("claude-sonnet-5-5", Some(500_000)),
            ("greenpt-large", None)
        ]
    );
}

#[sqlx::test]
async fn a_run_without_requests_is_marked_measured_and_stays_null_never_zero(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let log = Log {
        requests: vec![request("workspace-alpha", ago(10), Some(1.0), "x")],
        ..Log::default()
    };

    measure_runs(&pool, &log, &FirstHolder, now())
        .await
        .unwrap();

    assert_eq!(
        stored(&pool, id).await,
        Stored {
            cost_micro_usd: None,
            cost_source: None,
            input_tokens: None,
            output_tokens: None,
            measured: true
        }
    );
    assert!(model_rows(&pool, id).await.is_empty());
}

#[sqlx::test]
async fn a_runner_run_is_measured_by_the_run_id_its_requests_carry(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, None, "runner-builder", 60, 30).await;
    let mut mine = request(
        "workspace-alpha",
        ago(40),
        Some(0.4),
        "sub/claude-sonnet-5-5",
    );
    mine.request.session = None;
    mine.request.run = Some(id.to_string());
    let mut theirs = request(
        "workspace-alpha",
        ago(40),
        Some(9.0),
        "sub/claude-sonnet-5-5",
    );
    theirs.request.session = None;
    theirs.request.run = Some((id + 1000).to_string());
    let log = Log {
        requests: vec![mine, theirs],
        ..Log::default()
    };

    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, now())
            .await
            .unwrap(),
        1
    );

    assert_eq!(stored(&pool, id).await.cost_micro_usd, Some(400_000));
    let queries = log.queries.lock().unwrap();
    assert_eq!(
        (queries[0].sessions.len(), queries[0].runs.clone()),
        (0, vec![id.to_string()])
    );
}

#[sqlx::test]
async fn a_run_waits_five_minutes_for_late_logs_is_measured_hourly_and_dropped_after_a_day(
    pool: PgPool,
) {
    let s = seed(&pool, "alpha").await;
    let fresh = run(&pool, &s, Some(SESSION), "agent-1", 60, 3).await;
    let old = run(&pool, &s, Some("old-session"), "agent-2", 26 * 60, 25 * 60).await;
    let log = Log {
        requests: vec![request("workspace-alpha", ago(30), Some(0.5), "x")],
        ..Log::default()
    };

    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, now())
            .await
            .unwrap(),
        0,
        "ended 3 minutes ago"
    );
    let t1 = now() + TimeDelta::minutes(3);
    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, t1).await.unwrap(),
        1
    );
    assert_eq!(stored(&pool, fresh).await.cost_micro_usd, Some(500_000));
    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, t1 + TimeDelta::minutes(10))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        measure_runs(&pool, &log, &FirstHolder, t1 + TimeDelta::minutes(61))
            .await
            .unwrap(),
        1
    );
    assert!(!stored(&pool, old).await.measured);
}

#[sqlx::test]
async fn shares_of_a_request_are_rounded_when_stored(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let model = ModelMeasure {
        model: "m".to_owned(),
        connection: None,
        requests: 1.5,
        failed: 0.4,
        cost_usd: Some(0.123_456_7),
        input_tokens: 33.33,
        output_tokens: 66.67,
    };
    let canned = Canned(HashMap::from([(
        id,
        Measured {
            cost_usd: Some(0.123_456_7),
            input_tokens: 33.33,
            output_tokens: 66.67,
            models: vec![model],
        },
    )]));
    let log = Log {
        requests: vec![request("workspace-alpha", ago(40), Some(1.0), "x")],
        ..Log::default()
    };

    measure_runs(&pool, &log, &canned, now()).await.unwrap();

    let run = stored(&pool, id).await;
    assert_eq!(
        (run.cost_micro_usd, run.input_tokens, run.output_tokens),
        (Some(123_457), Some(33), Some(67))
    );
    let rows = model_rows(&pool, id).await;
    assert_eq!((rows[0].2, rows[0].3), (2, 0));
}

#[sqlx::test]
async fn cost_outside_runs_is_kept_per_day_backfilled_once_and_recomputed_hourly(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let other = seed(&pool, "beta").await;
    run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    sqlx::query("INSERT INTO agent_sessions (workspace_id, public_id, role, client_session) VALUES ($1, 'a1', 'builder', $2)")
        .bind(s.workspace)
        .bind(SESSION)
        .execute(&pool)
        .await
        .unwrap();
    let log = Log {
        requests: vec![
            request("workspace-alpha", ago(45), Some(5.0), "x"),
            request("workspace-alpha", ago(90), Some(0.4), "x"),
            request("workspace-alpha", ago(10 * 24 * 60), Some(0.1), "x"),
            request("workspace-alpha", ago(100 * 24 * 60), Some(7.0), "x"),
            request("workspace-beta", ago(90), Some(7.0), "x"),
        ],
        ..Log::default()
    };

    measure_outside_runs(&pool, &log, &FirstHolder, now())
        .await
        .unwrap();

    let first = outside_cost(&pool, s.workspace).await.unwrap().unwrap();
    assert_eq!(first.measured_at, "2026-11-20T12:00:00.000Z");
    assert_eq!(
        first.days,
        BTreeMap::from([
            ("2026-11-10".to_owned(), 0.1),
            ("2026-11-20".to_owned(), 0.4)
        ])
    );
    assert!(
        outside_cost(&pool, other.workspace)
            .await
            .unwrap()
            .is_none()
    );

    measure_outside_runs(&pool, &log, &FirstHolder, now() + TimeDelta::minutes(30))
        .await
        .unwrap();
    assert_eq!(
        log.queries.lock().unwrap().len(),
        1,
        "not again within the hour"
    );

    let later = now() + TimeDelta::hours(25);
    measure_outside_runs(&pool, &log, &FirstHolder, later)
        .await
        .unwrap();
    let again = outside_cost(&pool, s.workspace).await.unwrap().unwrap();
    assert_eq!(
        again.days.get("2026-11-10"),
        Some(&0.1),
        "days before the short window stay as they were"
    );
    let queries = log.queries.lock().unwrap();
    assert_eq!(
        queries[1].from,
        "2026-11-19T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
    );
    assert_eq!(
        queries[0].from,
        "2026-08-22T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
    );
}

#[sqlx::test]
async fn without_a_request_log_the_job_does_nothing(pool: PgPool) {
    let s = seed(&pool, "alpha").await;
    let id = run(&pool, &s, Some(SESSION), "agent-1", 60, 30).await;
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        gateway(dir.path(), &[])
            .measure_cost(&pool, &FirstHolder, now())
            .await
            .unwrap(),
        0
    );
    assert!(!stored(&pool, id).await.measured);
}
