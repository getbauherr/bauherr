#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Role;
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_forge::{CloseReason, ForgeWrite};
use bauherr_server::mirror::react_to_open_records;
use bauherr_server::runs::leases::{Enqueued, NewRun, enqueue};
use chrono::TimeDelta;
use common::{NOW, REPO, at};
use mirror_support::{Mirror, check};
use serde_json::{Value, json};
use sqlx::PgPool;

/// A Ticket of issue 1, reported by `jo`, with the issue mirrored.
async fn ticket(pool: PgPool) -> (Mirror, i64) {
    let m = Mirror::new(pool).await;
    m.issue("broken").await;
    m.settle().await;
    let record = m.ticket(1).await;
    (m, record)
}

async fn set(m: &Mirror, sql: &'static str) {
    sqlx::query(sql).execute(&m.app.pool).await.unwrap();
}

/// Brings the Ticket to Verify with pull request `pr` at `sha` as its patch `p1`.
async fn built(m: &Mirror, record: i64, pr: i64, sha: &str) {
    let build = json!({ "runId": "2", "patchId": "p1", "headSha": sha, "pr": pr });
    let events = [
        ("intake.accepted", json!({})),
        ("brief.submitted", json!({ "runId": "1" })),
        ("brief.approved", json!({ "by": "rule" })),
        ("build.submitted", build),
    ];
    for (kind, data) in events {
        m.append(record, kind, data).await;
    }
    set(m, "UPDATE records SET stage = 'verify'").await;
}

fn require(m: &Mirror, names: &[&str]) {
    let mut config = m.neighbours.engine.config.lock().unwrap();
    config.required_checks = true;
    config.required_check_names = names.iter().map(|name| (*name).to_owned()).collect();
}

async fn count(m: &Mirror, record: i64, kind: &str) -> usize {
    let types = m.event_types(record).await;
    types.iter().filter(|found| *found == kind).count()
}

async fn data_of(m: &Mirror, kind: &'static str) -> Value {
    sqlx::query_scalar("SELECT data FROM events WHERE type = $1")
        .bind(kind)
        .fetch_one(&m.app.pool)
        .await
        .unwrap()
}

async fn sync(m: &Mirror, times: usize) {
    for _ in 0..times {
        m.sync().await;
    }
}

fn advanced(m: &Mirror) -> Vec<i64> {
    m.neighbours.engine.advanced.lock().unwrap().clone()
}

#[sqlx::test]
async fn a_reply_of_the_reporter_after_the_question_is_appended_once(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let question = json!({ "kind": "question", "target": { "repo": REPO, "number": 1 } });
    m.append(record, "intake.asked", json!({ "round": 1 }))
        .await;
    m.append(record, "forge.write.done", question).await;
    set(&m, "UPDATE events SET created_at = '2025-12-01T00:00:00Z'").await;
    m.sync().await;
    m.forge().acting_as("eve");
    m.forge().comment_on_issue(REPO, 1, "me too").await.unwrap();
    m.forge().acting_as("jo");
    let status = format!("{DISCLOSURE}\n\nstatus");
    m.forge().comment_on_issue(REPO, 1, &status).await.unwrap();
    m.sync().await;
    assert_eq!(count(&m, record, "reporter.replied").await, 0);

    let answer = "the answer is yes";
    m.forge().comment_on_issue(REPO, 1, answer).await.unwrap();
    sync(&m, 3).await;

    assert_eq!(count(&m, record, "reporter.replied").await, 1);
    let actor: String =
        sqlx::query_scalar("SELECT actor FROM events WHERE type = 'reporter.replied'")
            .fetch_one(&m.app.pool)
            .await
            .unwrap();
    assert_eq!(actor, "reporter");
    assert_eq!(advanced(&m), [record]);
    assert_eq!(*m.neighbours.engine.statuses.lock().unwrap(), [0; 0]);
}

#[sqlx::test]
async fn finished_checks_of_the_head_are_appended_once(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    require(&m, &["ci"]);
    set(&m, "UPDATE products SET required_checks = 'ci'").await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    m.forge()
        .set_checks(REPO, &sha, vec![check("ci", "in_progress", None)]);
    m.sync().await;
    assert_eq!(count(&m, record, "checks.finished").await, 0);

    let passed = vec![check("ci", "completed", Some("success"))];
    m.forge().set_checks(REPO, &sha, passed);
    sync(&m, 3).await;

    assert_eq!(count(&m, record, "checks.finished").await, 1);
    assert_eq!(
        data_of(&m, "checks.finished").await,
        json!({ "patchId": "p1", "passed": true })
    );
    assert_eq!(advanced(&m), [record]);
}

#[sqlx::test]
async fn a_required_check_that_has_not_reported_is_waited_for(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    require(&m, &["ci", "e2e"]);
    set(&m, "UPDATE products SET required_checks = 'ci, e2e'").await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    let ci = check("ci", "completed", Some("success"));
    m.forge().set_checks(REPO, &sha, vec![ci.clone()]);
    sync(&m, 2).await;
    assert_eq!(count(&m, record, "checks.finished").await, 0);

    let e2e = check("e2e", "completed", Some("failure"));
    m.forge().set_checks(REPO, &sha, vec![ci, e2e]);
    sync(&m, 3).await;

    assert_eq!(
        data_of(&m, "checks.finished").await,
        json!({ "patchId": "p1", "passed": false })
    );
    assert_eq!(count(&m, record, "checks.finished").await, 1);
}

#[sqlx::test]
async fn checks_that_finished_before_the_patch_was_recorded_are_found_by_the_sweep(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    require(&m, &["ci"]);
    set(&m, "UPDATE products SET required_checks = 'ci'").await;
    let (pull, sha) = m.pull("fix", "").await;
    let passed = vec![check("ci", "completed", Some("success"))];
    m.forge().set_checks(REPO, &sha, passed);
    m.sync().await;
    built(&m, record, pull.number, &sha).await;
    m.sync().await;
    assert_eq!(count(&m, record, "checks.finished").await, 0);
    let engine = &m.neighbours.engine;

    for _ in 0..2 {
        react_to_open_records(&m.app.pool, engine, at(NOW))
            .await
            .unwrap();
    }

    assert_eq!(count(&m, record, "checks.finished").await, 1);
}

#[sqlx::test]
async fn a_product_that_requires_no_checks_gets_no_checks_event(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    let passed = vec![check("ci", "completed", Some("success"))];
    m.forge().set_checks(REPO, &sha, passed);

    m.sync().await;

    assert_eq!(count(&m, record, "checks.finished").await, 0);
    assert_eq!(advanced(&m), [0; 0]);
}

#[sqlx::test]
async fn a_merge_the_sync_sees_is_appended_once_with_the_merge_commit(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    let verified = json!({ "runId": "3", "patchId": "p1", "headSha": sha });
    m.append(record, "verify.passed", verified).await;
    set(&m, "UPDATE records SET stage = 'ship'").await;
    m.sync().await;
    let merged = m.forge().merge(REPO, pull.number).unwrap();

    m.later(TimeDelta::hours(25));
    sync(&m, 2).await;
    m.later(TimeDelta::hours(25));
    m.sync().await;

    assert_eq!(count(&m, record, "ship.merged").await, 1);
    assert_eq!(data_of(&m, "ship.merged").await, json!({ "sha": merged }));
}

#[sqlx::test]
async fn an_issue_closed_on_the_forge_closes_the_ticket_once(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let completed = CloseReason::Completed;
    m.forge().close_issue(REPO, 1, completed).await.unwrap();

    sync(&m, 3).await;

    assert_eq!(count(&m, record, "ticket.closed").await, 1);
    assert_eq!(
        data_of(&m, "ticket.closed").await,
        json!({ "reason": "closed-on-forge" })
    );
    assert_eq!(advanced(&m), [record]);
}

#[sqlx::test]
async fn a_ticket_the_factory_closed_itself_is_not_closed_again(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let duplicate = json!({ "reason": "duplicate" });
    m.append(record, "intake.closed", duplicate).await;
    let reason = CloseReason::Duplicate;
    m.forge().close_issue(REPO, 1, reason).await.unwrap();

    m.sync().await;

    assert_eq!(count(&m, record, "ticket.closed").await, 0);
}

#[sqlx::test]
async fn an_archived_ticket_is_restored_when_the_issue_the_factory_closed_is_open_again(
    pool: PgPool,
) {
    let (m, record) = ticket(pool).await;
    let engine = &m.neighbours.engine;
    let sweep = async || {
        react_to_open_records(&m.app.pool, engine, at(NOW))
            .await
            .unwrap();
        count(&m, record, "ticket.restored").await
    };
    m.append(record, "ticket.closed", json!({ "reason": "archived" }))
        .await;
    set(&m, "UPDATE records SET waiting_on = 'nobody'").await;
    assert_eq!(sweep().await, 0, "the factory wrote no close");

    let close = json!({ "kind": "close", "target": { "repo": REPO, "number": 1 } });
    m.append(record, "forge.write.done", close).await;
    set(&m, "UPDATE mirror_items SET state = 'closed'").await;
    assert_eq!(sweep().await, 0, "the issue is still closed");

    set(&m, "UPDATE mirror_items SET state = 'open'").await;
    assert_eq!(sweep().await, 1);
    assert_eq!(sweep().await, 1, "restored once");
}

#[sqlx::test]
async fn a_conflict_ends_the_live_verify_run_and_asks_for_the_status_comment(pool: PgPool) {
    let (m, record) = ticket(pool).await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    let new = NewRun {
        stage: Stage::Verify,
        role: Role::Reviewer,
        fingerprint: "fp",
    };
    let mut conn = m.app.pool.acquire().await.unwrap();
    let Enqueued::Created(run) = enqueue(&mut conn, record, &new).await.unwrap() else {
        panic!("the run exists");
    };
    drop(conn);
    let started = json!({ "stage": "verify", "runId": run.id.to_string(), "fingerprint": "fp" });
    m.append(record, "run.started", started).await;
    m.sync().await;
    assert_eq!(count(&m, record, "pull.conflicted").await, 0);

    m.forge()
        .set_mergeable(REPO, pull.number, Some(false))
        .unwrap();
    sync(&m, 3).await;

    assert_eq!(
        m.event_types(record).await[4..],
        ["run.started", "pull.conflicted", "run.released"]
    );
    assert_eq!(
        data_of(&m, "pull.conflicted").await,
        json!({ "patchId": "p1", "base": "main" })
    );
    assert_eq!(
        data_of(&m, "run.released").await,
        json!({ "stage": "verify", "runId": run.id.to_string() })
    );
    let status: String = sqlx::query_scalar("SELECT status FROM stage_runs WHERE id = $1")
        .bind(run.id)
        .fetch_one(&m.app.pool)
        .await
        .unwrap();
    assert_eq!(status, "released");
    assert_eq!(advanced(&m), [record]);
    assert_eq!(*m.neighbours.engine.statuses.lock().unwrap(), [record]);
}

/// A merged Ticket at Ship whose Product waits for the check `deploy`; returns the merge commit too.
async fn shipped(pool: PgPool) -> (Mirror, i64, String) {
    let (m, record) = ticket(pool).await;
    {
        let mut config = m.neighbours.engine.config.lock().unwrap();
        config.deploy_checks = true;
        config.deploy_names = vec!["deploy".to_owned()];
    }
    set(&m, "UPDATE products SET deploy_checks = 'deploy'").await;
    let (pull, sha) = m.pull("fix", "").await;
    built(&m, record, pull.number, &sha).await;
    let verified = json!({ "runId": "3", "patchId": "p1", "headSha": sha });
    m.append(record, "verify.passed", verified).await;
    m.sync().await;
    let merged = m.forge().merge(REPO, pull.number).unwrap();
    let shipped = json!({ "sha": merged });
    m.append(record, "ship.merged", shipped).await;
    set(
        &m,
        "UPDATE records SET stage = 'ship', waiting_on = 'agents'",
    )
    .await;
    set(&m, "UPDATE events SET created_at = '2026-11-19T10:00:00Z'").await;
    (m, record, merged)
}

#[sqlx::test]
async fn a_ticket_waiting_for_its_deployment_is_deployed_by_the_checks_of_the_merge(pool: PgPool) {
    let (m, record, merged) = shipped(pool).await;
    m.sync().await;
    assert_eq!(count(&m, record, "ship.deployed").await, 0);

    let deployed = vec![check("deploy", "completed", Some("success"))];
    m.forge().set_checks(REPO, &merged, deployed);
    sync(&m, 2).await;

    assert_eq!(count(&m, record, "ship.deployed").await, 1);
}

#[sqlx::test]
async fn a_deployment_without_a_result_stalls_at_the_limit(pool: PgPool) {
    let (m, record, _) = shipped(pool).await;
    let engine = &m.neighbours.engine;
    let stalled = async || {
        let now = m.app.state.clock.now();
        react_to_open_records(&m.app.pool, engine, now)
            .await
            .unwrap();
        count(&m, record, "ship.deploy-stalled").await
    };

    m.later(TimeDelta::minutes(29));
    assert_eq!(stalled().await, 0, "inside the limit");

    m.later(TimeDelta::minutes(1));
    assert_eq!(stalled().await, 1);
    assert_eq!(
        data_of(&m, "ship.deploy-stalled").await,
        json!({ "reason": "overdue", "checks": ["deploy"] })
    );
}
