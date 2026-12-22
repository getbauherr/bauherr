#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::manual_assert_eq
)]

mod common;
mod views_support;

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_server::views::capacity::{Capacity, capacity_of};
use bauherr_server::views::holds::{Hold, StageQueued, holds, no_agent_connected};
use bauherr_server::views::owner::waiting_on_owner;
use bauherr_server::views::rows::RowFilter;
use bauherr_server::views::stats::{StageStat, stage_stats};
use bauherr_server::views::stays::load_medians;
use chrono::{DateTime, TimeDelta, Utc};
use common::{NOW, TestApp, World, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{
    DAY, HOUR, Item, Spec, agent_session, ago, ev, ev_with, mirror_item, record, seed,
};

fn now() -> DateTime<Utc> {
    at(NOW)
}

fn filter(workspace: i64) -> RowFilter {
    RowFilter::new(workspace, now())
}

async fn stats(app: &TestApp, filter: &RowFilter) -> bauherr_server::views::stats::Stats {
    let mut conn = app.pool.acquire().await.unwrap();
    stage_stats(&mut conn, filter).await.unwrap()
}

fn stat(stats: &bauherr_server::views::stats::Stats, stage: Stage) -> &StageStat {
    stats
        .stages
        .iter()
        .find(|stat| stat.stage == stage)
        .unwrap()
}

async fn hold_list(app: &TestApp, workspace: i64) -> Vec<Hold> {
    let mut conn = app.pool.acquire().await.unwrap();
    holds(&mut conn, workspace, now()).await.unwrap()
}

#[sqlx::test]
async fn stage_stats_count_who_waits_in_each_stage_and_list_the_live_runs(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let found = stats(&app, &filter(world.alpha.workspace)).await;

    assert_eq!(
        found
            .stages
            .iter()
            .map(|stat| stat.stage)
            .collect::<Vec<_>>(),
        Stage::WORDS
            .iter()
            .map(|(_, stage)| *stage)
            .collect::<Vec<_>>()
    );
    let counts = |stage| {
        let counts = stat(&found, stage).counts;
        (
            counts.owner,
            counts.agents,
            counts.stuck,
            counts.others,
            stat(&found, stage).total,
        )
    };
    assert_eq!(counts(Stage::Intake), (0, 1, 0, 1, 2));
    assert_eq!(counts(Stage::Brief), (1, 0, 0, 1, 2));
    assert_eq!(
        counts(Stage::Build),
        (0, 1, 1, 0, 2),
        "the parked ticket is not counted"
    );
    assert_eq!(counts(Stage::Verify), (0, 1, 0, 0, 1));
    assert_eq!(counts(Stage::Ship), (0, 0, 0, 0, 0));
    assert_eq!(
        counts(Stage::Done),
        (0, 0, 0, 0, 2),
        "the done lane totals the tickets finished in the last seven days"
    );

    let runs: Vec<(Stage, i64, Role, Option<&str>, &str)> = found
        .stages
        .iter()
        .flat_map(|stat| {
            stat.runs.iter().map(move |run| {
                (
                    stat.stage,
                    run.number,
                    run.role,
                    run.leased_by.as_deref(),
                    run.status.as_str(),
                )
            })
        })
        .collect();
    assert_eq!(
        runs,
        [
            (Stage::Intake, 1, Role::Builder, None, "queued"),
            (Stage::Build, 4, Role::Builder, Some("builder-1"), "claimed"),
            (Stage::Verify, 5, Role::Reviewer, None, "queued"),
        ]
    );
    assert_eq!(found.totals.shipped_last7_days, 1);
}

#[sqlx::test]
async fn stage_stats_stay_within_the_workspace_and_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;

    let beta = stats(&app, &filter(world.beta.workspace)).await;
    assert_eq!(stat(&beta, Stage::Intake).total, 1);
    assert_eq!(beta.stages.iter().map(|stat| stat.total).sum::<i64>(), 1);

    let other = stats(
        &app,
        &filter(world.alpha.workspace).product(world.other_product),
    )
    .await;
    assert_eq!(stat(&other, Stage::Brief).total, 1);
    assert_eq!(other.stages.iter().map(|stat| stat.total).sum::<i64>(), 1);
}

#[sqlx::test]
async fn the_median_stay_per_stage_counts_stays_that_ended_in_the_last_thirty_days(pool: PgPool) {
    let app = TestApp::new(pool);
    let alpha = World::seed(&app.pool, "alpha").await;
    let beta = World::seed(&app.pool, "beta").await;
    let accepted = |minutes| ev(minutes, "intake.accepted");
    for (number, created, events) in [
        (1, 600, vec![accepted(500)]),
        (
            2,
            900,
            vec![
                accepted(600),
                ev_with(400, "brief.approved", json!({ "by": "owner" })),
            ],
        ),
        (3, 41 * DAY, vec![accepted(40 * DAY)]),
        (
            4,
            32 * DAY,
            vec![accepted(31 * DAY), ev(HOUR, "request.commented")],
        ),
    ] {
        record(
            &app.pool,
            &alpha,
            Spec::new(number, "build", "agents")
                .created(created)
                .events(events),
        )
        .await;
    }
    record(
        &app.pool,
        &beta,
        Spec::new(1, "build", "agents")
            .created(5000)
            .events(vec![accepted(1000)]),
    )
    .await;

    let medians = load_medians(
        &app.pool,
        &filter(alpha.workspace),
        now() - TimeDelta::days(30),
    )
    .await
    .unwrap();
    assert_eq!(
        medians.get(&Stage::Intake),
        Some(&12_000.0),
        "100 and 300 minutes"
    );
    assert_eq!(
        medians.get(&Stage::Brief),
        Some(&12_000.0),
        "ticket 2 spent 200 minutes in Brief"
    );
    assert_eq!(
        medians.get(&Stage::Build),
        None,
        "ticket 2 is still in Build"
    );
    assert_eq!(medians.get(&Stage::Done), None);

    let all = stats(&app, &filter(alpha.workspace)).await;
    assert_eq!(stat(&all, Stage::Intake).median_seconds, Some(12_000.0));
    assert_eq!(stat(&all, Stage::Verify).median_seconds, None);
}

#[sqlx::test]
async fn the_owner_count_includes_stuck_tickets_and_those_no_session_takes(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;

    assert_eq!(waiting_on_owner(&app.pool, w, now()).await.unwrap(), 3);
    agent_session(&app.pool, &world.alpha, "reviewer-1", "reviewer", 1).await;
    assert_eq!(waiting_on_owner(&app.pool, w, now()).await.unwrap(), 2);
    assert_eq!(
        waiting_on_owner(&app.pool, world.beta.workspace, now())
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test]
async fn capacity_counts_sessions_seen_in_the_last_two_minutes_and_their_busy_slots(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    let capacity = |at| capacity_of(&app.pool, w, at);

    assert_eq!(
        capacity(now()).await.unwrap(),
        Capacity {
            builders: 1,
            reviewers: 0,
            slots: 2,
            busy: 1
        }
    );
    agent_session(&app.pool, &world.alpha, "reviewer-1", "reviewer", 1).await;
    agent_session(&app.pool, &world.alpha, "reviewer-late", "reviewer", 3).await;
    let gone = agent_session(&app.pool, &world.alpha, "builder-gone", "builder", 0).await;
    sqlx::query("UPDATE agent_sessions SET disconnected_at = $2 WHERE id = $1")
        .bind(gone)
        .bind(ago(0))
        .execute(&app.pool)
        .await
        .unwrap();
    agent_session(&app.pool, &world.beta, "beta-builder", "builder", 0).await;
    assert_eq!(
        capacity(now()).await.unwrap(),
        Capacity {
            builders: 1,
            reviewers: 1,
            slots: 4,
            busy: 1
        },
        "late, disconnected and foreign sessions do not count"
    );
    assert_eq!(
        capacity(now() + TimeDelta::hours(1)).await.unwrap(),
        Capacity {
            builders: 0,
            reviewers: 0,
            slots: 0,
            busy: 0
        },
        "an hour on, nobody was seen in the last two minutes"
    );
    sqlx::query("UPDATE stage_runs SET lease_expires_at = $1 WHERE status = 'claimed'")
        .bind(ago(1))
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        capacity(now()).await.unwrap().busy,
        0,
        "an expired lease is not busy"
    );
}

#[sqlx::test]
async fn holds_start_with_the_runs_nobody_takes_and_the_stuck_tickets(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;

    assert_eq!(
        hold_list(&app, w).await,
        [
            Hold::NoAgentConnected {
                role: "reviewer".to_owned(),
                queued: 1,
                by_stage: vec![StageQueued {
                    stage: Stage::Verify,
                    queued: 1
                }],
            },
            Hold::TicketsStuck {
                tickets: vec![bauherr_server::views::holds::StuckTicket {
                    record_id: world.tickets.stuck,
                    repo: "acme/app".to_owned(),
                    number: 9,
                }],
            },
        ]
    );
    assert_eq!(
        hold_list(&app, world.beta.workspace).await,
        [] as [Hold; 0],
        "another Workspace holds nothing: its builder run has a session"
    );
    let mut conn = app.pool.acquire().await.unwrap();
    assert_eq!(
        no_agent_connected(&mut conn, w, now()).await.unwrap().len(),
        1
    );
}

#[sqlx::test]
async fn a_role_with_a_silent_session_holds_its_queued_runs_by_stage(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    sqlx::query("UPDATE agent_sessions SET last_seen_at = $1 WHERE public_id = 'builder-1'")
        .bind(ago(11))
        .execute(&app.pool)
        .await
        .unwrap();

    let found = hold_list(&app, w).await;
    assert_eq!(
        &found[..2],
        [
            Hold::NoAgentConnected {
                role: "builder".to_owned(),
                queued: 1,
                by_stage: vec![StageQueued {
                    stage: Stage::Intake,
                    queued: 1
                }],
            },
            Hold::NoAgentConnected {
                role: "reviewer".to_owned(),
                queued: 1,
                by_stage: vec![StageQueued {
                    stage: Stage::Verify,
                    queued: 1
                }],
            },
        ]
    );
    sqlx::query("UPDATE agent_sessions SET last_seen_at = $1 WHERE public_id = 'builder-1'")
        .bind(ago(9))
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        hold_list(&app, w).await.len(),
        2,
        "seen nine minutes ago is still connected"
    );
}

#[sqlx::test]
async fn a_runner_product_holds_only_runs_that_waited_ten_minutes(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();

    let found = hold_list(&app, w).await;
    assert_eq!(
        found[0],
        Hold::RunnerIdle { queued: 2 },
        "no session holds for a runner product"
    );
    assert_eq!(found.len(), 2);

    sqlx::query("UPDATE stage_runs SET created_at = $1 WHERE status = 'queued'")
        .bind(ago(5))
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(
        !hold_list(&app, w)
            .await
            .iter()
            .any(|hold| matches!(hold, Hold::RunnerIdle { .. })),
        "a run queued five minutes ago is not idle yet"
    );
}

#[sqlx::test]
async fn an_observing_product_holds_the_tickets_that_wait_in_it(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    sqlx::query("UPDATE products SET state = 'observing' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();

    let found = hold_list(&app, world.alpha.workspace).await;
    assert_eq!(
        found[0],
        Hold::ProductObserving {
            product: world.alpha.product,
            name: "p".to_owned(),
            waiting: 7,
        },
        "live tickets: five waiting, the parked one and the stuck one"
    );
    assert!(hold_list(&app, world.beta.workspace).await.is_empty());
}

#[sqlx::test]
async fn a_failed_sync_is_held_with_its_error_in_its_own_workspace_only(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    for (source, error) in [
        (world.alpha.source, "boom"),
        (world.beta.source, "elsewhere"),
    ] {
        sqlx::query("UPDATE ticket_sources SET last_error = $2, last_polled_at = $3 WHERE id = $1")
            .bind(source)
            .bind(error)
            .bind(ago(5))
            .execute(&app.pool)
            .await
            .unwrap();
    }

    let found = hold_list(&app, world.alpha.workspace).await;
    assert_eq!(
        found.last().unwrap(),
        &Hold::SyncFailed {
            repo: "acme/app".to_owned(),
            error: "boom".to_owned(),
            at: Some("2026-11-19T09:55:00.000Z".to_owned()),
        }
    );
    assert_eq!(found.len(), 3);
}

async fn waiting_for_checks(app: &TestApp, world: &views_support::Seeded) -> i64 {
    sqlx::query("UPDATE products SET required_checks = 'ci' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        common::REPO,
        Item::pull(60, "Fix it", vec![]),
    )
    .await;
    record(
        &app.pool,
        &world.alpha,
        Spec::new(40, "verify", "agents").events(vec![ev_with(
            2 * HOUR,
            "build.submitted",
            json!({ "patchId": "p1", "headSha": "abc123", "pr": 60 }),
        )]),
    )
    .await
}

#[sqlx::test]
async fn checks_that_did_not_start_within_an_hour_are_held(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    let waiting = waiting_for_checks(&app, &world).await;
    let started = |found: &[Hold]| {
        found
            .iter()
            .any(|hold| matches!(hold, Hold::ChecksNotStarted { .. }))
    };

    let found = hold_list(&app, w).await;
    assert_eq!(
        found.last().unwrap(),
        &Hold::ChecksNotStarted {
            record_id: waiting,
            number: 40,
            waited_minutes: 120
        }
    );

    let pull: i64 = sqlx::query_scalar("SELECT id FROM mirror_items WHERE number = 60")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO mirror_checks (workspace_id, item_id, sha, name) VALUES ($1, $2, 'abc123', 'ci')")
        .bind(w)
        .bind(pull)
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(
        !started(&hold_list(&app, w).await),
        "a check ran on the head commit"
    );

    sqlx::query("DELETE FROM mirror_checks")
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(started(&hold_list(&app, w).await));
    common::event(
        &app.pool,
        w,
        waiting,
        ago(30),
        "checks.finished",
        "factory",
        &json!({ "patchId": "p1" }),
    )
    .await;
    assert!(!started(&hold_list(&app, w).await), "the checks finished");
    sqlx::query("DELETE FROM events WHERE type = 'checks.finished'")
        .execute(&app.pool)
        .await
        .unwrap();

    sqlx::query(
        "UPDATE events SET created_at = $1 WHERE type = 'build.submitted' AND record_id = $2",
    )
    .bind(ago(30))
    .bind(waiting)
    .execute(&app.pool)
    .await
    .unwrap();
    assert!(
        !started(&hold_list(&app, w).await),
        "pushed half an hour ago"
    );
    assert!(!started(&hold_list(&app, world.beta.workspace).await));
}

#[sqlx::test]
async fn a_not_started_ticket_names_why_checks_may_be_missing(pool: PgPool) {
    use bauherr_server::views::not_started::{NotStartedCause, NotStartedFilter, load_not_started};
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    let waiting = waiting_for_checks(&app, &world).await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ask = NotStartedFilter {
        workspace: w,
        now: now(),
        product: None,
        record: None,
    };

    let ci_down = load_not_started(&mut conn, &ask).await.unwrap();
    assert_eq!(
        (ci_down[0].cause, ci_down[0].text.as_str()),
        (
            NotStartedCause::CiDown,
            "No workflow ran on the last 10 pull requests either: CI is down or missing."
        )
    );
    assert_eq!(
        (ci_down[0].product, ci_down[0].record_id),
        (world.alpha.product, waiting)
    );

    sqlx::query(
        "INSERT INTO mirror_checks (workspace_id, item_id, sha, name) VALUES ($1, $2, 'old', 'ci')",
    )
    .bind(w)
    .bind(world.pull_item)
    .execute(&app.pool)
    .await
    .unwrap();
    let no_workflow = load_not_started(&mut conn, &ask).await.unwrap();
    assert_eq!(
        (no_workflow[0].cause, no_workflow[0].text.as_str()),
        (
            NotStartedCause::NoWorkflow,
            "No workflow matched this change."
        )
    );

    sqlx::query(
        "UPDATE mirror_items SET conflict_sha = head_sha, base_ref = 'main' WHERE number = 60",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let conflict = load_not_started(&mut conn, &ask).await.unwrap();
    assert_eq!(
        (conflict[0].cause, conflict[0].text.as_str()),
        (
            NotStartedCause::Conflict,
            "The pull request conflicts with main: a conflicting pull request gets no CI."
        )
    );

    let other_product = NotStartedFilter {
        product: Some(world.other_product),
        ..ask
    };
    assert!(
        load_not_started(&mut conn, &other_product)
            .await
            .unwrap()
            .is_empty()
    );
    let one_record = NotStartedFilter {
        record: Some(waiting),
        ..ask
    };
    assert_eq!(
        load_not_started(&mut conn, &one_record)
            .await
            .unwrap()
            .len(),
        1
    );
}
