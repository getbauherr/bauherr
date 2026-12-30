#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;

use bauherr_core::readiness::{CheckId, Fix, Status};
use bauherr_server::clock::Clock;
use bauherr_server::readiness::{NotStartedCause, NotStartedFilter, load_not_started};
use chrono::TimeDelta;
use common::event;
use readiness_support::Bench;
use serde_json::json;
use sqlx::PgPool;

const HOUR: TimeDelta = TimeDelta::hours(1);

async fn waiting(bench: &Bench, later: TimeDelta) -> Vec<bauherr_server::readiness::NotStarted> {
    let filter = NotStartedFilter {
        workspace: bench.world.workspace,
        now: bench.app.clock.now() + later,
        product: None,
        record: None,
    };
    let mut conn = bench.app.pool.acquire().await.unwrap();
    load_not_started(&mut conn, &filter).await.unwrap()
}

/// A ticket in Verify with its pull request pushed at `NOW`, and the pull request.
async fn waiting_for_checks(bench: &Bench) -> (i64, i64) {
    let item = bench.pull(2, "sha1", TimeDelta::zero()).await;
    let record = bench.verifying(1, 2, "sha1", TimeDelta::zero()).await;
    (record, item)
}

#[sqlx::test]
async fn a_push_without_a_check_run_is_held_after_an_hour_and_a_check_run_clears_it(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let (record, item) = waiting_for_checks(&bench).await;

    assert_eq!(waiting(&bench, TimeDelta::minutes(30)).await, []);
    let found = waiting(&bench, TimeDelta::minutes(61)).await;
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].record_id, found[0].number), (record, 1));
    assert_eq!(found[0].waited_minutes, 61);
    assert_eq!(found[0].product, bench.world.product);

    bench.check_run(item, "sha1").await;
    assert_eq!(waiting(&bench, TimeDelta::minutes(61)).await, []);
}

#[sqlx::test]
async fn a_product_that_requires_no_checks_holds_nothing(pool: PgPool) {
    let bench = Bench::new(pool).await;
    waiting_for_checks(&bench).await;
    bench
        .sql("UPDATE products SET required_checks = NULL")
        .await;

    assert_eq!(waiting(&bench, TimeDelta::minutes(61)).await, []);
    bench
        .sql("UPDATE products SET required_checks = '  '")
        .await;
    assert_eq!(waiting(&bench, TimeDelta::minutes(61)).await, []);
}

#[sqlx::test]
async fn a_finished_check_event_of_the_push_a_parked_ticket_and_a_finished_one_hold_nothing(
    pool: PgPool,
) {
    let bench = Bench::new(pool).await;
    let (record, _) = waiting_for_checks(&bench).await;
    let later = TimeDelta::minutes(61);

    bench.sql("UPDATE records SET parked = 'later'").await;
    assert_eq!(waiting(&bench, later).await, []);
    bench
        .sql("UPDATE records SET parked = NULL, waiting_on = 'nobody'")
        .await;
    assert_eq!(waiting(&bench, later).await, []);
    bench
        .sql("UPDATE records SET waiting_on = 'agents', stage = 'ship'")
        .await;
    assert_eq!(waiting(&bench, later).await, []);
    bench.sql("UPDATE records SET stage = 'verify'").await;
    assert_eq!(waiting(&bench, later).await.len(), 1);

    let now = bench.app.clock.now();
    let data = json!({"patchId": "p1"});
    event(
        &bench.app.pool,
        bench.world.workspace,
        record,
        now,
        "checks.finished",
        "factory",
        &data,
    )
    .await;
    assert_eq!(waiting(&bench, later).await, []);
}

#[sqlx::test]
async fn the_conflict_of_the_pull_request_is_the_cause(pool: PgPool) {
    let bench = Bench::new(pool).await;
    waiting_for_checks(&bench).await;
    bench
        .sql("UPDATE mirror_items SET conflict_sha = head_sha, base_ref = 'main' WHERE kind = 'pr'")
        .await;

    let found = waiting(&bench, HOUR + TimeDelta::minutes(1)).await;

    assert_eq!(found[0].cause, NotStartedCause::Conflict);
    assert!(found[0].text.contains("conflicts with main"));
}

#[sqlx::test]
async fn no_check_on_any_recent_pull_means_ci_is_down_and_a_check_elsewhere_means_no_matching_workflow(
    pool: PgPool,
) {
    let bench = Bench::new(pool).await;
    waiting_for_checks(&bench).await;
    let later = HOUR + TimeDelta::minutes(1);

    let down = waiting(&bench, later).await;
    assert_eq!(down[0].cause, NotStartedCause::CiDown);
    assert!(down[0].text.contains("CI is down or missing"));

    let other = bench.pull(3, "sha2", TimeDelta::zero()).await;
    bench.check_run(other, "sha2").await;
    let some = waiting(&bench, later).await;
    assert_eq!(some[0].cause, NotStartedCause::NoWorkflow);
    assert_eq!(some[0].text, "No workflow matched this change.");
}

#[sqlx::test]
async fn the_oldest_push_comes_first_and_the_filters_narrow_the_search(pool: PgPool) {
    let bench = Bench::new(pool).await;
    bench.pull(2, "sha1", TimeDelta::zero()).await;
    bench.pull(4, "sha3", TimeDelta::zero()).await;
    let newer = bench.verifying(1, 2, "sha1", TimeDelta::hours(2)).await;
    let older = bench.verifying(3, 4, "sha3", TimeDelta::hours(5)).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let all = NotStartedFilter {
        workspace: bench.world.workspace,
        now: bench.app.clock.now(),
        product: None,
        record: None,
    };

    let found = load_not_started(&mut conn, &all).await.unwrap();
    assert_eq!(
        found
            .iter()
            .map(|entry| entry.record_id)
            .collect::<Vec<_>>(),
        [older, newer]
    );
    let one = NotStartedFilter {
        record: Some(newer),
        ..all
    };
    assert_eq!(load_not_started(&mut conn, &one).await.unwrap().len(), 1);
    let elsewhere = NotStartedFilter {
        product: Some(bench.world.product + 1),
        ..all
    };
    assert_eq!(load_not_started(&mut conn, &elsewhere).await.unwrap(), []);
    let other_workspace = NotStartedFilter {
        workspace: bench.world.workspace + 1,
        ..all
    };
    assert_eq!(
        load_not_started(&mut conn, &other_workspace).await.unwrap(),
        []
    );
}

#[sqlx::test]
async fn the_wait_shows_as_the_live_line_of_the_readiness_with_a_link_to_the_ticket(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let (record, _) = waiting_for_checks(&bench).await;
    bench.app.clock.advance(TimeDelta::minutes(61));

    let view = bench.view().await;

    let item = view
        .items
        .iter()
        .find(|item| item.finding.id == CheckId::ChecksNotStarted)
        .unwrap();
    assert_eq!(item.finding.status, Status::Gap);
    assert!(matches!(
        &item.finding.fix,
        Some(Fix::Link { href, .. }) if *href == format!("/tickets/{record}")
    ));
}
