#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use bauherr_forge::github::{Auth, Github, GithubConfig};
use bauherr_forge::http::{Options, Shared};
use bauherr_forge::{Budget, ForgeError, ForgeKind, ForgeRead};
use bauherr_server::forge_io::limits::{
    ForgeLimits, PauseReason, PollSource, active_holds, connection_of_record, hold_for_error,
    hold_for_record_error, hold_for_record_outage, hold_of, hold_of_product, hold_of_record,
    is_forge_outage, is_low_budget, poll_waits, read_limits, save_budget,
};
use chrono::{DateTime, TimeDelta, Utc};
use common::{NewRecord, World, at, connection};
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn start() -> DateTime<Utc> {
    at(common::NOW)
}

fn minutes(n: i64) -> TimeDelta {
    TimeDelta::minutes(n)
}

fn limited_until(reset_at: DateTime<Utc>) -> ForgeError {
    ForgeError::rate_limited(ForgeKind::Github, "GET", "/x", 403, 0, reset_at)
}

fn down() -> ForgeError {
    ForgeError::from_status(ForgeKind::Github, "GET", "/issues", 502, "Bad Gateway")
}

async fn set_limits(pool: &PgPool, connection: i64, value: &Value) {
    sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
        .bind(connection)
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
}

async fn stored(pool: &PgPool, connection: i64) -> Option<Value> {
    sqlx::query_scalar("SELECT forge_limits FROM connections WHERE id = $1")
        .bind(connection)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn polled_at(pool: &PgPool, source: i64, at: DateTime<Utc>) {
    sqlx::query("UPDATE ticket_sources SET last_polled_at = $2 WHERE id = $1")
        .bind(source)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test]
async fn a_used_up_rate_limit_holds_forge_work_until_the_reset(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    let reset = start() + minutes(10);

    let hold = hold_for_error(&mut conn, world.connection, &limited_until(reset), start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hold.reason, PauseReason::RateLimit);
    assert_eq!(hold.until, reset);
    assert_eq!(hold.message, "GitHub limit reached, resumes at 10:10 UTC");

    let holds = active_holds(&pool, world.workspace, start()).await.unwrap();
    assert_eq!(
        holds.iter().map(|h| h.message.as_str()).collect::<Vec<_>>(),
        ["GitHub limit reached, resumes at 10:10 UTC"]
    );
    let source = PollSource {
        id: world.source,
        connection: world.connection,
    };
    let during = start() + minutes(5);
    assert!(poll_waits(&mut conn, source, during).await.unwrap());
    assert!(
        hold_of(&pool, world.connection, during)
            .await
            .unwrap()
            .is_some()
    );

    let after = start() + minutes(11);
    assert!(!poll_waits(&mut conn, source, after).await.unwrap());
    assert!(
        hold_of(&pool, world.connection, after)
            .await
            .unwrap()
            .is_none()
    );
    let holds = active_holds(&pool, world.workspace, after).await.unwrap();
    assert_eq!(holds, vec![]);
}

#[sqlx::test]
async fn an_outage_holds_forge_work_for_two_minutes(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();

    let hold = hold_for_error(&mut conn, world.connection, &down(), start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hold.reason, PauseReason::Outage);
    assert_eq!(
        hold.message,
        "GitHub is not answering, retrying at 10:02 UTC"
    );
    assert!(
        hold_of(&pool, world.connection, start() + minutes(3))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn the_message_names_the_forge_of_the_connection(pool: PgPool) {
    let workspace = common::workspace(&pool, "alpha").await;
    let gitlab = connection(&pool, workspace, "gitlab").await;
    let mut conn = pool.acquire().await.unwrap();
    let hold = hold_for_error(&mut conn, gitlab, &down(), start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        hold.message,
        "GitLab is not answering, retrying at 10:02 UTC"
    );
}

#[sqlx::test]
async fn other_errors_hold_nothing(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    let errors = [
        ForgeError::from_status(ForgeKind::Github, "PUT", "/merge", 422, "nope"),
        ForgeError::from_status(ForgeKind::Github, "GET", "/x", 404, "gone"),
        ForgeError::from_status(ForgeKind::Github, "GET", "/x", 403, "forbidden"),
    ];
    for error in errors {
        let hold = hold_for_error(&mut conn, world.connection, &error, start())
            .await
            .unwrap();
        assert!(hold.is_none(), "{error}");
    }
    assert!(stored(&pool, world.connection).await.is_none());
}

#[sqlx::test]
async fn a_hold_in_force_is_never_shortened(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    let reset = start() + minutes(10);
    hold_for_error(&mut conn, world.connection, &limited_until(reset), start())
        .await
        .unwrap();

    let kept = hold_for_error(&mut conn, world.connection, &down(), start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((kept.reason, kept.until), (PauseReason::RateLimit, reset));

    let longer = limited_until(start() + minutes(20));
    let extended = hold_for_error(&mut conn, world.connection, &longer, start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(extended.until, start() + minutes(20));
}

#[sqlx::test]
async fn a_hold_moves_the_connection_updated_at(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    sqlx::query("UPDATE connections SET updated_at = '2020-01-01T00:00:00Z' WHERE id = $1")
        .bind(world.connection)
        .execute(&pool)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    hold_for_error(&mut conn, world.connection, &down(), start())
        .await
        .unwrap();
    let touched: bool = sqlx::query_scalar(
        "SELECT updated_at > '2021-01-01T00:00:00Z' FROM connections WHERE id = $1",
    )
    .bind(world.connection)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(touched);
}

#[sqlx::test]
async fn below_twenty_percent_a_source_is_polled_every_five_minutes(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    let source = PollSource {
        id: world.source,
        connection: world.connection,
    };
    let reset = start() + minutes(60);
    set_limits(
        &pool,
        world.connection,
        &json!({ "limit": 5000, "remaining": 900, "resetAt": reset }),
    )
    .await;

    assert!(!poll_waits(&mut conn, source, start()).await.unwrap());
    polled_at(&pool, world.source, start()).await;
    let soon = start() + minutes(1);
    assert!(poll_waits(&mut conn, source, soon).await.unwrap());
    let due = start() + minutes(5);
    assert!(!poll_waits(&mut conn, source, due).await.unwrap());
}

#[sqlx::test]
async fn with_twenty_percent_left_a_source_is_polled_every_run(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    let source = PollSource {
        id: world.source,
        connection: world.connection,
    };
    let enough = json!({ "limit": 5000, "remaining": 1100 });
    set_limits(&pool, world.connection, &enough).await;
    polled_at(&pool, world.source, start()).await;
    let soon = start() + minutes(1);
    assert!(!poll_waits(&mut conn, source, soon).await.unwrap());
}

#[test]
fn a_low_budget_counts_until_its_reset() {
    let reset = start() + minutes(60);
    let limits = |limit, remaining, reset_at| ForgeLimits {
        limit,
        remaining,
        reset_at,
        ..ForgeLimits::default()
    };
    let cases = [
        (
            limits(Some(5000.0), Some(900.0), Some(reset)),
            start(),
            true,
        ),
        (limits(Some(5000.0), Some(900.0), None), start(), true),
        (limits(Some(5000.0), Some(1000.0), None), start(), false),
        (limits(Some(5000.0), Some(1100.0), None), start(), false),
        (limits(Some(5000.0), Some(900.0), Some(reset)), reset, false),
        (limits(Some(0.0), Some(0.0), None), start(), false),
        (limits(Some(5000.0), None, None), start(), false),
        (limits(None, Some(10.0), None), start(), false),
        (ForgeLimits::default(), start(), false),
    ];
    for (given, now, low) in cases {
        assert_eq!(is_low_budget(&given, now), low, "{given:?} at {now}");
    }
}

#[sqlx::test]
async fn the_budget_the_forge_reported_is_stored_and_keeps_the_hold(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let mut conn = pool.acquire().await.unwrap();
    hold_for_error(&mut conn, world.connection, &down(), start())
        .await
        .unwrap();

    sqlx::query("UPDATE connections SET updated_at = '2020-01-01T00:00:00Z' WHERE id = $1")
        .bind(world.connection)
        .execute(&pool)
        .await
        .unwrap();
    let budget = Budget {
        limit: 5000,
        remaining: 4321,
        reset_at: DateTime::from_timestamp(1_900_000_000, 0),
        observed_at: start(),
    };
    save_budget(&pool, world.connection, Some(budget))
        .await
        .unwrap();

    let stored = stored(&pool, world.connection).await.unwrap();
    assert_eq!(stored["limit"], 5000);
    assert_eq!(stored["remaining"], 4321);
    assert_eq!(stored["resetAt"], "2030-03-17T17:46:40.000Z");
    assert_eq!(stored["observedAt"], "2026-11-19T10:00:00.000Z");
    assert_eq!(stored["pauseReason"], "outage");
    let untouched: bool = sqlx::query_scalar(
        "SELECT updated_at = '2020-01-01T00:00:00Z' FROM connections WHERE id = $1",
    )
    .bind(world.connection)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(untouched);
    let read = read_limits(&pool, world.connection).await.unwrap();
    assert_eq!(read.kind, "github");
    assert_eq!(read.limits.remaining, Some(4321.0));
}

#[sqlx::test]
async fn a_budget_without_a_reset_is_stored_as_null(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let budget = Budget {
        limit: 60,
        remaining: 3,
        reset_at: None,
        observed_at: start(),
    };
    save_budget(&pool, world.connection, Some(budget))
        .await
        .unwrap();
    assert_eq!(
        stored(&pool, world.connection).await.unwrap()["resetAt"],
        Value::Null
    );
}

#[sqlx::test]
async fn no_budget_writes_nothing(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    save_budget(&pool, world.connection, None).await.unwrap();
    assert!(stored(&pool, world.connection).await.is_none());
}

#[sqlx::test]
async fn the_budget_of_the_driver_lands_under_the_connection(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-limit", "5000")
                .insert_header("x-ratelimit-remaining", "4321")
                .insert_header("x-ratelimit-reset", "1900000000")
                .set_body_json(json!({ "login": "jo" })),
        )
        .mount(&server)
        .await;
    let github = Github::new(
        GithubConfig {
            api_url: Some(server.uri()),
            auth: Auth::pat("t"),
            options: Options {
                budget_key: Some(world.connection.to_string()),
                ..Options::default()
            },
        },
        Arc::new(Shared::default()),
    );
    github.whoami().await.unwrap();

    save_budget(&pool, world.connection, ForgeRead::budget(&github))
        .await
        .unwrap();

    let read = read_limits(&pool, world.connection).await.unwrap().limits;
    assert_eq!((read.limit, read.remaining), (Some(5000.0), Some(4321.0)));
    assert_eq!(read.reset_at, DateTime::from_timestamp(1_900_000_000, 0));
}

#[sqlx::test]
async fn a_missing_connection_reads_as_github_without_limits(pool: PgPool) {
    let read = read_limits(&pool, 4242).await.unwrap();
    assert_eq!(read.kind, "github");
    assert_eq!(read.limits, ForgeLimits::default());
}

#[sqlx::test]
async fn holds_follow_a_record_and_a_product_to_their_connection(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let other = World::seed(&pool, "beta").await;
    let new = NewRecord {
        number: 1,
        stage: "brief",
        waiting_on: "owner",
        data: json!({}),
        events: &[],
    };
    let record = common::record(&pool, &world, start(), new).await;
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(
        connection_of_record(&pool, record).await.unwrap(),
        Some(world.connection)
    );
    assert_eq!(connection_of_record(&pool, 999).await.unwrap(), None);
    assert!(
        hold_of_record(&mut conn, record, start())
            .await
            .unwrap()
            .is_none()
    );

    let hold = hold_for_record_error(&mut conn, record, &down(), start())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hold.reason, PauseReason::Outage);
    assert!(
        hold_of_record(&mut conn, record, start())
            .await
            .unwrap()
            .is_some()
    );
    let product = hold_of_product(&mut conn, world.workspace, world.product, start());
    assert!(product.await.unwrap().is_some());
    let foreign = hold_of_product(&mut conn, other.workspace, other.product, start());
    assert!(foreign.await.unwrap().is_none());
    let holds = active_holds(&pool, other.workspace, start()).await.unwrap();
    assert_eq!(holds, vec![]);
    let outage = down();
    let unknown = hold_for_record_error(&mut conn, 999, &outage, start());
    assert_eq!(unknown.await.unwrap(), None);
    let refused = ForgeError::from_status(ForgeKind::Github, "PUT", "/merge", 422, "nope");
    let refused = hold_for_record_error(&mut conn, record, &refused, start());
    assert_eq!(refused.await.unwrap(), None);
    assert_eq!(
        hold_for_record_outage(&mut conn, 999, start())
            .await
            .unwrap(),
        None
    );
    let later = start() + minutes(10);
    let git = hold_for_record_outage(&mut conn, record, later)
        .await
        .unwrap();
    assert_eq!(git.unwrap().until, later + minutes(2));
}

#[test]
fn an_outage_is_a_forge_that_did_not_answer() {
    let cases = [
        (down(), true),
        (
            ForgeError::Transient {
                message: "api.github.com request timed out after 30s".to_owned(),
                status: None,
            },
            true,
        ),
        (
            ForgeError::from_status(ForgeKind::Github, "GET", "/x", 404, "gone"),
            false,
        ),
        (
            ForgeError::Unexpected {
                message: "git push: error: 503 while pushing".to_owned(),
            },
            true,
        ),
        (
            ForgeError::Unexpected {
                message: "unrelated text".to_owned(),
            },
            false,
        ),
    ];
    for (error, outage) in cases {
        assert_eq!(is_forge_outage(&error), outage, "{error}");
    }
}
