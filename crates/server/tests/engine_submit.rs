#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use bauherr_core::events::{AppEvent, Closed, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::stages::NO_MOCKUP;
use bauherr_server::engine::{EngineError, Outside, SubmitResult};
use bauherr_server::runs::leases::{Claimed, Expired, NewRun, enqueue};
use bauherr_server::store::records::{StoredRecord, read_record};
use bauherr_server::store::runs::{RunStatus, read_run};
use chrono::TimeDelta;
use engine_support::{BUILDER, Rig, Wiring, brief, intake, refusal};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

async fn started(pool: PgPool) -> (Rig, i64, Claimed) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    let claimed = rig.claim(BUILDER, "x").await;
    assert_eq!(claimed.run.record_id, id);
    (rig, id, claimed)
}

fn token(claimed: &Claimed) -> &str {
    claimed.token.expose()
}

async fn problems(rig: &Rig, claimed: &Claimed, result: &Value) -> Vec<(String, String)> {
    let SubmitResult::Retry { problems } = rig.submit(claimed, result).await.unwrap() else {
        panic!("the result was not refused for a fix turn");
    };
    problems.into_iter().map(|p| (p.path, p.message)).collect()
}

#[sqlx::test]
async fn a_wrong_token_is_refused_and_changes_nothing(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let before = read_record(rig.pool(), id).await.unwrap();
    let run = claimed.run.id;

    let refused = rig.engine.submit(run, "wrong", &intake()).await;
    assert_eq!(
        refusal(refused),
        format!(
            "WrongLeaseToken: The lease token does not belong to run {run}: use the token next_work returned."
        )
    );
    let status = read_run(rig.pool(), run).await.unwrap().status;
    assert_eq!(status, RunStatus::Claimed);
    assert_eq!(read_record(rig.pool(), id).await.unwrap(), before);
    assert_eq!(rig.view(id).await.count("intake.accepted"), 0);
}

#[sqlx::test]
async fn a_result_is_taken_once_and_stored_as_the_module_read_it(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let taken = rig.submit(&claimed, &intake()).await.unwrap();
    assert_eq!(taken, SubmitResult::Accepted);

    let again = refusal(rig.submit(&claimed, &intake()).await);
    assert!(again.starts_with("RunNotClaimed: "), "{again}");
    assert_eq!(rig.view(id).await.count("intake.accepted"), 1);
    let run = read_run(rig.pool(), claimed.run.id).await.unwrap();
    assert_eq!(run.status, RunStatus::Submitted);
    assert_eq!(run.result["outcome"], "accepted");
}

#[sqlx::test]
async fn an_invalid_result_gets_one_fix_turn_then_the_run_fails(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let first = problems(&rig, &claimed, &json!({ "outcome": "maybe" })).await;
    assert!(first.iter().any(|(path, _)| path == "outcome"), "{first:?}");
    let run = read_run(rig.pool(), claimed.run.id).await.unwrap();
    assert_eq!((run.status, run.attempt), (RunStatus::Claimed, 1));

    let SubmitResult::Failed { problems } = rig.submit(&claimed, &json!({})).await.unwrap() else {
        panic!("the second invalid result fails the run");
    };
    let run = read_run(rig.pool(), claimed.run.id).await.unwrap();
    assert_eq!((run.status, run.attempt), (RunStatus::Failed, 1));
    assert_eq!(run.error, Some(serde_json::to_string(&problems).unwrap()));
    let events = rig.bench.events(id).await;
    let failed = AppEvent::RunFailed {
        stage: Stage::Intake,
        run_id: claimed.run.id.to_string(),
        reason: "invalid-result".to_owned(),
    };
    assert_eq!(events.iter().filter(|event| **event == failed).count(), 1);
    assert_eq!(rig.view(id).await.count("run.started"), 2);
}

#[sqlx::test]
async fn a_valid_result_on_the_fix_turn_is_accepted(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    problems(&rig, &claimed, &json!({ "outcome": "maybe" })).await;
    let taken = rig.submit(&claimed, &intake()).await.unwrap();
    assert_eq!(taken, SubmitResult::Accepted);
    assert_eq!(rig.view(id).await.stage, "brief");
}

#[sqlx::test]
async fn of_two_submits_at_once_exactly_one_goes_through(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let result = intake();
    let (one, two) = tokio::join!(rig.submit(&claimed, &result), rig.submit(&claimed, &result));
    let (taken, refused) = if one.is_ok() { (one, two) } else { (two, one) };
    assert_eq!(taken.unwrap(), SubmitResult::Accepted);
    assert!(refusal(refused).starts_with("RunNotClaimed: "));
    let view = rig.view(id).await;
    assert_eq!(
        (view.count("intake.accepted"), view.count("run.started")),
        (1, 2)
    );
}

#[sqlx::test]
async fn a_result_for_a_closed_ticket_or_a_stage_without_a_module_is_refused(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.record().await;
    let ship = NewRun {
        stage: Stage::Ship,
        role: Role::Verifier,
        fingerprint: "manual",
    };
    let mut conn = rig.pool().acquire().await.unwrap();
    enqueue(&mut conn, id, &ship).await.unwrap();
    let shipping = rig.claim(Role::Verifier, "y").await;
    assert_eq!(
        refusal(rig.submit(&shipping, &json!({})).await),
        "ModuleMissing: No module is registered for stage ship: register one."
    );

    let closed = AppEvent::TicketClosed {
        reason: Closed::Archived,
        note: None,
    };
    rig.append(id, closed).await;
    let run = shipping.run.id;
    assert_eq!(
        refusal(rig.submit(&shipping, &json!({})).await),
        format!("RecordClosed: Record {id} is closed: stop working on run {run}.")
    );
}

async fn mockup(rig: &Rig, id: i64, run: i64) {
    sqlx::query(
        "INSERT INTO attachments
           (workspace_id, record_id, run_id, stage, kind, caption, content_type, content, token_hash,
            lease_hash, expires_at)
         VALUES ($1, $2, $3, 'brief', 'mockup', 'List', 'image/png', '\\x00', 't', 'l', now())",
    )
    .bind(rig.bench.world.workspace)
    .bind(id)
    .bind(run)
    .execute(rig.pool())
    .await
    .unwrap();
}

#[sqlx::test]
async fn a_brief_names_real_tickets_and_shows_a_visible_change(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    rig.submit(&claimed, &intake()).await.unwrap();
    let claimed = rig.claim(BUILDER, "x").await;

    let mut wrong = brief(false);
    wrong["relations"] = json!([{ "type": "blocked-by", "ticket": 99, "reason": "needs it" }]);
    wrong["visible"] = json!(true);
    let unknown = "#99 is not another ticket of this repository: use a real ticket number or drop the relation.";
    assert_eq!(
        problems(&rig, &claimed, &wrong).await,
        [
            ("relations.0.ticket".to_owned(), unknown.to_owned()),
            ("visible".to_owned(), NO_MOCKUP.to_owned()),
        ]
    );

    let mut shown = brief(false);
    shown["visible"] = json!(true);
    mockup(&rig, id, claimed.run.id).await;
    let taken = rig.submit(&claimed, &shown).await.unwrap();
    assert_eq!(taken, SubmitResult::Accepted);
    assert_eq!(rig.view(id).await.count("brief.submitted"), 1);
}

#[sqlx::test]
async fn a_product_worked_by_the_runner_needs_no_mockup(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    rig.set_product("UPDATE products SET executor = 'runner' WHERE id = $1")
        .await;
    rig.submit(&claimed, &intake()).await.unwrap();
    let mut shown = brief(false);
    shown["visible"] = json!(true);
    assert_eq!(rig.work(id, BUILDER, &shown).await, SubmitResult::Accepted);
}

#[sqlx::test]
async fn a_failed_run_keeps_its_reason_and_a_new_run_is_queued(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let run = claimed.run.id;
    let wrong = rig.engine.fail_run(run, "wrong", "boom").await;
    assert!(refusal(wrong).starts_with("WrongLeaseToken: "));

    let long = format!("  the agent crashed {}", "x".repeat(400));
    rig.engine
        .fail_run(run, token(&claimed), &long)
        .await
        .unwrap();
    let stored = read_run(rig.pool(), run).await.unwrap();
    let reason = stored.error.unwrap();
    assert_eq!(stored.status, RunStatus::Failed);
    assert_eq!(reason.len(), 300);
    assert!(reason.starts_with("the agent crashed xxx"));
    let view = rig.view(id).await;
    assert_eq!(
        view.types[view.types.len() - 2..],
        ["run.failed", "run.started"]
    );

    let again = rig.engine.fail_run(run, token(&claimed), "again").await;
    assert!(refusal(again).starts_with("RunNotClaimed: "));

    let next = rig.claim(BUILDER, "x").await;
    let blank = rig.engine.fail_run(next.run.id, token(&next), "  ").await;
    blank.unwrap();
    let stored = read_run(rig.pool(), next.run.id).await.unwrap();
    assert_eq!(stored.error.as_deref(), Some("the run failed"));
}

#[sqlx::test]
async fn a_released_run_is_logged_and_a_new_run_is_queued(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    let run = claimed.run.id;
    let wrong = rig.engine.release_run(run, "wrong", None).await;
    assert!(refusal(wrong).starts_with("WrongLeaseToken: "));
    assert_eq!(rig.view(id).await.count("run.released"), 0);

    rig.engine
        .release_run(run, token(&claimed), None)
        .await
        .unwrap();
    let view = rig.view(id).await;
    assert_eq!(
        view.types[view.types.len() - 2..],
        ["run.released", "run.started"]
    );
    assert_eq!(rig.run_statuses(id).await, ["released", "queued"]);
}

#[sqlx::test]
async fn only_a_run_whose_lease_has_passed_expires_and_two_in_a_row_ask_the_owner(pool: PgPool) {
    let (rig, id, claimed) = started(pool).await;
    assert_eq!(rig.engine.expire_runs().await.unwrap(), []);

    rig.bench.app.clock.advance(TimeDelta::minutes(31));
    let expired = Expired {
        run_id: claimed.run.id,
        record_id: id,
        stage: Stage::Intake,
    };
    assert_eq!(rig.engine.expire_runs().await.unwrap(), [expired]);
    assert_eq!(rig.run_statuses(id).await, ["expired", "queued"]);
    assert_eq!(
        rig.view(id).await.types,
        ["run.started", "run.expired", "run.started"]
    );
    let events = rig.bench.events(id).await;
    let logged = AppEvent::RunExpired {
        stage: Stage::Intake,
        run_id: claimed.run.id.to_string(),
        reason: "no heartbeat for 30 minutes".to_owned(),
    };
    assert_eq!(events[1], logged);

    let second = rig.claim(BUILDER, "y").await;
    assert_ne!(second.run.id, claimed.run.id);
    rig.bench.app.clock.advance(TimeDelta::minutes(31));
    assert_eq!(rig.engine.expire_runs().await.unwrap().len(), 1);
    let view = rig.view(id).await;
    assert_eq!(view.at().2.as_deref(), Some("question:failed-runs"));
    assert_eq!(view.options(), ["retry", "retry-with-guidance", "discard"]);
}

/// The first run that asks whether it may start gets a database error.
struct FailsOnce(AtomicBool);

#[async_trait]
impl Outside for FailsOnce {
    async fn start_refusal(
        &self,
        _conn: &mut PgConnection,
        _stored: &StoredRecord,
        _stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        if self.0.swap(false, Ordering::SeqCst) {
            return Err(sqlx::Error::PoolTimedOut);
        }
        Ok(None)
    }
}

#[sqlx::test]
async fn an_advance_that_fails_after_an_expiry_does_not_keep_the_other_records_from_theirs(
    pool: PgPool,
) {
    let outside = Arc::new(FailsOnce(AtomicBool::new(false)));
    let rig = Rig::with(pool, Wiring::Bare, outside.clone()).await;
    let (one, two) = (rig.fresh().await, rig.fresh().await);
    rig.claim(BUILDER, "x").await;
    rig.claim(BUILDER, "y").await;
    rig.bench.app.clock.advance(TimeDelta::minutes(31));
    outside.0.store(true, Ordering::SeqCst);

    let swept = rig.engine.expire_runs().await;

    assert!(matches!(swept, Err(EngineError::Db(_))), "{swept:?}");
    let mut statuses = [rig.run_statuses(one).await, rig.run_statuses(two).await];
    statuses.sort();
    assert_eq!(statuses[0], ["expired"]);
    assert_eq!(statuses[1], ["expired", "queued"]);
}

struct Paced;

#[async_trait]
impl Outside for Paced {
    async fn start_refusal(
        &self,
        _conn: &mut PgConnection,
        _stored: &StoredRecord,
        stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        Ok((stage == Stage::Brief).then(|| "3 Brief cards wait on the owner (limit 3)".to_owned()))
    }
}

#[sqlx::test]
async fn a_run_that_may_not_start_parks_the_ticket_with_the_reason(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Bare, Arc::new(Paced)).await;
    let id = rig.fresh().await;
    rig.accepted(id, BUILDER, &intake()).await;
    let view = rig.view(id).await;
    assert_eq!((view.stage, view.waiting_on), ("brief", "nobody"));
    assert_eq!(
        view.parked.as_deref(),
        Some("3 Brief cards wait on the owner (limit 3)")
    );
    assert_eq!(rig.run_statuses(id).await, ["submitted"]);
}

#[sqlx::test]
async fn a_verdict_of_the_session_that_built_the_patch_is_refused(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, pull) = rig.to_verify().await;
    rig.accepted(id, Role::Reviewer, &engine_support::review(&pull, "p1"))
        .await;
    let proofs = rig.proofs(id).await;
    let verdict = engine_support::verify(&pull, "p1", &proofs, true);
    let claimed = rig.claim(Role::Verifier, "exec-builder").await;
    assert_eq!(
        problems(&rig, &claimed, &verdict).await,
        [(
            String::new(),
            "Gate author: this session built the patch, and a verdict needs a non-author: release the run."
                .to_owned()
        )]
    );
    assert_eq!(rig.view(id).await.stage, "verify");
}
