#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod runner_server_support;
mod writer_support;

use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_forge::fake::Op;
use bauherr_runner::{Lease, Outcome, RunnerError, Sealed, Server, Verdict, Work};
use bauherr_server::store::runs::RunStatus;
use chrono::TimeDelta;
use common::REPO;
use engine_support::{REVIEWER, VERIFIER, review, verify};
use runner_server_support::Desk;
use serde_json::{Value, json};
use sqlx::PgPool;
use writer_support::{failing, github};

/// What the agent of a Build writes: the result without the fields the Runner fills in.
fn built() -> Value {
    let check = |criterion: &str| json!({ "criterion": criterion, "status": "met", "pointer": "src/list.ts" });
    json!({
        "selfCheck": [check("c1"), check("c2"), check("c3")],
        "handoff": "Open the list page and check the rows.",
        "addressed": [],
    })
}

fn result(result: Value, head_sha: &str, pushed: bool) -> Outcome {
    Outcome::Result {
        result,
        sealed: Some(Sealed {
            head_sha: head_sha.to_owned(),
            patch_id: "p1".to_owned(),
            pushed,
        }),
    }
}

/// A claimed Build whose branch is pushed: the work and the head of the branch.
async fn build_pushed(desk: &Desk) -> (Work, String) {
    let work = desk.claim().await;
    assert_eq!(work.stage, "build");
    let head = desk.pushed(&work.checkout.branch);
    (work, head)
}

async fn at_build(pool: PgPool) -> (Desk, i64, Work, String) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.to_brief(false).await;
    let (work, head) = build_pushed(&desk).await;
    (desk, record, work, head)
}

fn pulls(desk: &Desk) -> usize {
    desk.rig.bench.app.forge.pull_requests(REPO).len()
}

async fn paused_until(desk: &Desk) -> Option<String> {
    sqlx::query_scalar("SELECT forge_limits->>'pausedUntil' FROM connections WHERE id = $1")
        .bind(desk.rig.bench.world.connection)
        .fetch_one(desk.pool())
        .await
        .unwrap()
}

fn held(taken: Result<Verdict, RunnerError>) -> String {
    match taken {
        Err(RunnerError::Held(sentence)) => sentence,
        other => panic!("the forge was not on hold: {other:?}"),
    }
}

#[sqlx::test]
async fn a_pushed_build_opens_the_pull_request_and_the_ticket_moves_on(pool: PgPool) {
    let (desk, record, work, head) = at_build(pool).await;
    let lease = &work.lease;
    let taken = desk
        .server
        .submit(lease, result(built(), &head, true))
        .await;
    assert_eq!(taken, Ok(Verdict::Accepted));

    let opened = desk.rig.bench.app.forge.pull_requests(REPO);
    let [pull] = opened.as_slice() else {
        panic!("one pull request: {opened:?}");
    };
    assert_eq!(
        (pull.title.as_str(), pull.head.as_str(), pull.base.as_str()),
        (
            "Show the rows in the list",
            work.checkout.branch.as_str(),
            "main"
        )
    );
    assert!(
        pull.body.starts_with(&format!(
            "{DISCLOSURE}\n\n## Goal\nShow the rows in the list"
        )),
        "{}",
        pull.body
    );

    let run = desk.run(lease).await;
    assert_eq!(run.status, RunStatus::Submitted);
    assert_eq!(
        (
            &run.result["pr"],
            &run.result["headSha"],
            &run.result["patchId"]
        ),
        (&json!(pull.number), &json!(head), &json!("p1"))
    );
    let view = desk.rig.view(record).await;
    assert_eq!(
        (
            view.count("build.submitted"),
            view.count("forge.write.done")
        ),
        (1, view.count("forge.write.started"))
    );
    let next = desk.last_run(record).await;
    assert_eq!(
        (next.stage.as_str(), next.role.as_str(), next.status),
        ("verify", "reviewer", RunStatus::Queued)
    );
}

#[sqlx::test]
async fn a_refused_result_gets_one_correction_and_no_second_pull_request(pool: PgPool) {
    let (desk, _, work, head) = at_build(pool).await;
    let lease = &work.lease;
    let wrong = json!({ "handoff": "" });
    let Ok(Verdict::Refused(problems)) = desk
        .server
        .submit(lease, result(wrong.clone(), &head, true))
        .await
    else {
        panic!("the first result was not refused for a correction");
    };
    assert!(
        problems.iter().any(|problem| problem.path == "handoff"),
        "{problems:?}"
    );
    let run = desk.run(lease).await;
    assert_eq!(
        (run.status, run.attempt, pulls(&desk)),
        (RunStatus::Claimed, 1, 1)
    );

    let taken = desk
        .server
        .submit(lease, result(built(), &head, true))
        .await;
    assert_eq!((taken, pulls(&desk)), (Ok(Verdict::Accepted), 1));
}

#[sqlx::test]
async fn a_result_refused_twice_fails_the_run(pool: PgPool) {
    let (desk, record, work, head) = at_build(pool).await;
    let lease = &work.lease;
    let wrong = json!({ "handoff": "" });
    let first = desk
        .server
        .submit(lease, result(wrong.clone(), &head, true))
        .await;
    assert!(matches!(first, Ok(Verdict::Refused(_))), "{first:?}");
    let second = desk.server.submit(lease, result(wrong, &head, true)).await;
    assert_eq!(second, Ok(Verdict::Failed));

    let run = desk.run(lease).await;
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.error.unwrap().contains("handoff"));
    assert_eq!(desk.rig.view(record).await.count("run.failed"), 1);
}

#[sqlx::test]
async fn a_build_that_was_sent_back_reports_its_pull_request_and_opens_none(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let (record, pull) = desk.rig.to_verify().await;
    desk.rig
        .accepted(record, REVIEWER, &review(&pull, "p1"))
        .await;
    let proofs = desk.rig.proofs(record).await;
    let changes = verify(&pull, "p1", &proofs, false);
    desk.rig.accepted(record, VERIFIER, &changes).await;
    let work = desk.claim().await;
    let head = desk.rig.push("fix").await;

    let outcome = Outcome::Result {
        result: built(),
        sealed: Some(Sealed {
            head_sha: head.clone(),
            patch_id: "p2".to_owned(),
            pushed: true,
        }),
    };
    assert_eq!(
        desk.server.submit(&work.lease, outcome).await,
        Ok(Verdict::Accepted)
    );
    let run = desk.run(&work.lease).await;
    assert_eq!(
        (&run.result["pr"], &run.result["headSha"], pulls(&desk)),
        (&json!(pull.number), &json!(head), 1)
    );
}

#[sqlx::test]
async fn a_review_gets_the_commit_and_the_patch_of_the_checkout_and_no_pull_request(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let (_, pull) = desk.rig.to_verify().await;
    let work = desk.claim().await;
    let taken = desk
        .server
        .submit(
            &work.lease,
            result(json!({ "findings": [] }), &pull.sha, false),
        )
        .await;
    assert_eq!(taken, Ok(Verdict::Accepted));
    assert_eq!(
        desk.run(&work.lease).await.result,
        json!({ "patchId": "p1", "headSha": pull.sha, "findings": [] })
    );
    assert_eq!(pulls(&desk), 1);
}

#[sqlx::test]
async fn a_stage_that_leaves_no_commit_hands_in_the_result_as_it_is(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    let outcome = Outcome::Result {
        result: engine_support::intake(),
        sealed: None,
    };
    assert_eq!(
        desk.server.submit(&lease, outcome).await,
        Ok(Verdict::Accepted)
    );
    assert_eq!(desk.rig.view(record).await.stage, "brief");
}

#[sqlx::test]
async fn a_failed_run_keeps_its_reason(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let lease = desk.claim().await.lease;
    let failed = |reason: &str| Outcome::Failed {
        reason: reason.to_owned(),
    };
    let reason = "the agent ended without a result message: connection reset by peer";
    assert_eq!(
        desk.server.submit(&lease, failed(reason)).await,
        Ok(Verdict::Failed)
    );
    let run = desk.run(&lease).await;
    assert_eq!(
        (run.status, run.error.as_deref()),
        (RunStatus::Failed, Some(reason))
    );
    assert_eq!(desk.rig.view(record).await.count("run.failed"), 1);
    assert_eq!(paused_until(&desk).await, None);
    assert!(matches!(
        desk.server.submit(&lease, failed("again")).await,
        Err(RunnerError::LeaseLost(_))
    ));
}

async fn released_without_a_failure(desk: &Desk, record: i64, lease: &Lease) {
    assert_eq!(desk.run(lease).await.status, RunStatus::Released);
    let view = desk.rig.view(record).await;
    assert_eq!(
        (view.count("run.released"), view.count("run.failed")),
        (1, 0)
    );
    assert_eq!(
        desk.parked(record).await.as_deref(),
        Some("GitHub is not answering, retrying at 10:02 UTC")
    );
    assert!(
        desk.server.claim().await.unwrap().is_none(),
        "nothing runs while the Connection is on hold"
    );
}

#[sqlx::test]
async fn a_forge_that_is_down_holds_the_run_and_it_runs_again_later(pool: PgPool) {
    let (desk, record, work, head) = at_build(pool).await;
    let forge = &desk.rig.bench.app.forge;
    let down = github("POST", 502, "Bad Gateway");
    forge.fail(failing(Op::OpenPullRequest, down, Some(1)));

    let taken = desk
        .server
        .submit(&work.lease, result(built(), &head, true))
        .await;
    assert_eq!(
        held(taken),
        "GitHub is not answering, retrying at 10:02 UTC"
    );
    assert_eq!(
        paused_until(&desk).await.as_deref(),
        Some("2026-11-19T10:02:00.000Z")
    );
    desk.server.release(&work.lease).await.unwrap();
    released_without_a_failure(&desk, record, &work.lease).await;
    assert_eq!(pulls(&desk), 0);

    desk.rig.bench.app.clock.advance(TimeDelta::minutes(3));
    desk.rig.engine.advance(record).await.unwrap();
    let (again, head) = build_pushed(&desk).await;
    let taken = desk
        .server
        .submit(&again.lease, result(built(), &head, true))
        .await;
    assert_eq!((taken, pulls(&desk)), (Ok(Verdict::Accepted), 1));
    assert_eq!(desk.rig.view(record).await.count("run.failed"), 0);
}

#[sqlx::test]
async fn a_run_claimed_while_the_connection_is_on_hold_is_given_back(pool: PgPool) {
    let desk = Desk::new(pool).await;
    let record = desk.rig.fresh().await;
    let queued = desk.last_run(record).await;
    sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
        .bind(desk.rig.bench.world.connection)
        .bind(json!({ "pausedUntil": "2026-11-19T10:02:00.000Z", "pauseReason": "outage" }))
        .execute(desk.pool())
        .await
        .unwrap();
    assert!(desk.server.claim().await.unwrap().is_none());
    let lease = Lease {
        run_id: queued.id,
        token: String::new(),
    };
    released_without_a_failure(&desk, record, &lease).await;
}

#[sqlx::test]
async fn a_git_command_that_did_not_reach_the_forge_holds_the_run(pool: PgPool) {
    let (desk, record, work, _) = at_build(pool).await;
    let reason = "git fetch origin main failed: fatal: unable to access \
                  'https://github.com/acme/app.git/': Could not resolve host: github.com";
    let outcome = Outcome::Failed {
        reason: reason.to_owned(),
    };
    assert_eq!(
        desk.server.submit(&work.lease, outcome).await,
        Ok(Verdict::Failed)
    );
    released_without_a_failure(&desk, record, &work.lease).await;
}

#[sqlx::test]
async fn an_observing_product_gets_no_pull_request_and_the_run_fails_with_the_refusal(
    pool: PgPool,
) {
    let (desk, record, work, head) = at_build(pool).await;
    desk.rig.bench.set_product_state("observing").await;
    let before = desk.rig.bench.write_events(record).await.len();
    let refused = desk
        .server
        .submit(&work.lease, result(built(), &head, true))
        .await;
    let Err(RunnerError::Server(reason)) = refused else {
        panic!("the pull request was not refused: {refused:?}");
    };
    assert!(
        reason.contains("is observing: nothing is written to the forge"),
        "{reason}"
    );
    assert_eq!(
        (
            pulls(&desk),
            desk.rig.bench.write_events(record).await.len()
        ),
        (0, before)
    );

    let failed = Outcome::Failed {
        reason: reason.clone(),
    };
    desk.server.submit(&work.lease, failed).await.unwrap();
    let run = desk.run(&work.lease).await;
    assert_eq!((run.status, run.error), (RunStatus::Failed, Some(reason)));
}
