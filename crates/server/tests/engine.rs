#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use bauherr_core::events::AppEvent;
use bauherr_core::fingerprint::fingerprint;
use bauherr_core::state::Checks;
use bauherr_forge::ForgeError;
use bauherr_forge::fake::FakeForge;
use bauherr_server::engine::{Check, Decision, MAX_ADVANCE_STEPS, Outside, SubmitResult, Unwired};
use bauherr_server::state::{Merge, MergeError, MergeTarget};
use bauherr_server::store::records::read_record;
use common::REPO;
use engine_support::{
    BUILDER, REVIEWER, Rig, VERIFIER, Wiring, brief, build, choose, intake, review, until_blocked,
    verify,
};
use serde_json::json;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use writer_support::Bench;

fn at(
    stage: &'static str,
    on: &'static str,
    card: Option<&str>,
) -> (&'static str, &'static str, Option<String>) {
    (stage, on, card.map(str::to_owned))
}

#[sqlx::test]
async fn a_ticket_runs_from_intake_to_done_and_stops_where_it_should(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    assert_eq!(rig.view(id).await.at(), at("intake", "agents", None));
    rig.engine.advance(id).await.unwrap();
    assert_eq!(rig.view(id).await.count("run.started"), 1);

    rig.accepted(id, BUILDER, &intake()).await;
    assert_eq!(rig.view(id).await.at(), at("brief", "agents", None));
    rig.accepted(id, BUILDER, &brief(false)).await;
    assert_eq!(rig.view(id).await.at(), at("build", "agents", None));
    let pull = rig.pull("fix").await;
    rig.accepted(id, BUILDER, &build(&pull, "p1")).await;
    assert_eq!(rig.view(id).await.at(), at("verify", "agents", None));
    rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let proofs = rig.proofs(id).await;
    rig.accepted(id, VERIFIER, &verify(&pull, "p1", &proofs, true))
        .await;

    let view = rig.view(id).await;
    assert_eq!(view.at(), at("ship", "owner", Some("result:result")));
    assert_eq!(view.card.unwrap().seq, 12);
    let merged = rig.bench.app.merge.merged();
    assert_eq!(merged.len(), 1);
    assert_eq!(
        (merged[0].pr, &merged[0].head_sha),
        (pull.number, &pull.sha)
    );

    rig.answer(id, "result", "accept").await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.at(), at("done", "nobody", None));
    assert_eq!(
        view.types,
        [
            "run.started",
            "intake.accepted",
            "run.started",
            "brief.submitted",
            "brief.approved",
            "run.started",
            "build.submitted",
            "run.started",
            "review.submitted",
            "run.started",
            "verify.passed",
            "ship.merged",
            "result.accepted",
        ]
    );
    assert_eq!(rig.run_statuses(id).await, ["submitted"; 5]);
}

#[sqlx::test]
async fn an_open_decision_holds_the_brief_until_the_owner_answers_it(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    let view = rig.view(id).await;
    assert_eq!(view.at(), at("brief", "owner", Some("brief:open-decision")));
    let seq = view.card.unwrap().seq;
    assert_eq!(seq, 4);

    rig.engine.advance(id).await.unwrap();
    rig.engine.advance(id).await.unwrap();
    assert_eq!(rig.seq(id).await, seq, "an open card keeps its seq");

    let answers = [("d1".to_owned(), "a".to_owned())].into();
    let approve = Decision {
        answers: Some(answers),
        ..choose("brief", "approve")
    };
    rig.decide(id, approve).await.unwrap();
    assert_eq!(rig.view(id).await.at(), at("build", "agents", None));
    let decision = &read_record(rig.pool(), id).await.unwrap().record.decisions[0];
    assert_eq!(decision.answer.as_deref(), Some("a"));
    assert_eq!(decision.at.as_deref(), Some("2026-11-19T10:00:00.000Z"));
}

struct GreenChecks;

impl Outside for GreenChecks {
    fn checks_state(&self, checks: &[Check], required: &[String]) -> Checks {
        let green = |name: &String| {
            checks
                .iter()
                .any(|check| check.name == *name && check.conclusion.as_deref() == Some("success"))
        };
        if required.iter().all(green) {
            Checks::Passed
        } else {
            Checks::Pending
        }
    }
}

#[sqlx::test]
async fn required_checks_hold_the_verdict_until_they_are_green(pool: PgPool) {
    let rig = Rig::with(pool, Wiring::Bare, Arc::new(GreenChecks)).await;
    rig.set_product("UPDATE products SET required_checks = 'ci' WHERE id = $1")
        .await;
    let (id, pull) = rig.to_verify().await;
    rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    assert_eq!(rig.view(id).await.at(), at("verify", "agents", None));
    assert_eq!(rig.run_statuses(id).await.last().unwrap(), "submitted");

    let finished = AppEvent::ChecksFinished {
        patch_id: "p1".to_owned(),
        passed: true,
    };
    rig.append(id, finished).await;
    rig.engine.advance(id).await.unwrap();
    assert_eq!(rig.run_statuses(id).await.last().unwrap(), "queued");

    let proofs = rig.proofs(id).await;
    let verdict = verify(&pull, "p1", &proofs, true);
    let claimed = rig.claim(VERIFIER, "exec-verifier").await;
    let SubmitResult::Retry { problems } = rig.submit(&claimed, &verdict).await.unwrap() else {
        panic!("the checks of the commit are not in the Mirror yet");
    };
    assert_eq!(
        problems[0].message,
        "Gate checks: c1 is verified by a test or command but the checks are pending: wait for green checks, or mark it open."
    );

    sqlx::query(
        "INSERT INTO mirror_checks (workspace_id, item_id, sha, name, status, conclusion)
         VALUES ($1, $2, $3, 'ci', 'completed', 'success')",
    )
    .bind(rig.bench.world.workspace)
    .bind(rig.bench.item(pull.number).await)
    .bind(&pull.sha)
    .execute(rig.pool())
    .await
    .unwrap();
    assert_eq!(
        rig.submit(&claimed, &verdict).await.unwrap(),
        SubmitResult::Accepted
    );
    assert_eq!(
        rig.view(id).await.at(),
        at("ship", "owner", Some("result:result"))
    );
}

#[sqlx::test]
async fn three_changes_verdicts_ask_the_owner_and_allow_exactly_one_more_round(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, mut pull) = rig.to_verify().await;
    for n in 1..=3 {
        let taken = rig.verdict(id, &pull, &format!("p{n}"), false).await;
        assert_eq!(taken, SubmitResult::Accepted);
        if n < 3 {
            assert_eq!(rig.view(id).await.at(), at("build", "agents", None));
            pull.sha = rig.push("fix").await;
            rig.accepted(id, BUILDER, &build(&pull, &format!("p{}", n + 1)))
                .await;
        }
    }
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        at("build", "owner", Some("question:verify-rounds"))
    );
    assert_eq!(
        view.options(),
        [
            "one-more-round",
            "accept-anyway",
            "drop-criteria",
            "discard"
        ]
    );

    rig.answer(id, "question:verify-rounds", "one-more-round")
        .await
        .unwrap();
    assert_eq!(rig.view(id).await.at(), at("build", "agents", None));
    pull.sha = rig.push("fix").await;
    rig.accepted(id, BUILDER, &build(&pull, "p4")).await;
    rig.verdict(id, &pull, "p4", false).await;
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        at("build", "owner", Some("question:verify-rounds"))
    );
    assert_eq!(
        view.options(),
        [
            "drop-criteria",
            "accept-anyway",
            "one-more-round",
            "discard"
        ]
    );
    assert_eq!(view.count("build.submitted"), 4);
}

#[sqlx::test]
async fn a_refused_merge_fails_the_ship_run_and_asks_at_once(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, pull) = rig.to_verify().await;
    let refusal = MergeError::NotReady("Required review is missing".to_owned());
    rig.bench.app.merge.refuse(refusal);
    rig.verdict(id, &pull, "p1", true).await;

    let view = rig.view(id).await;
    assert_eq!(
        view.types[view.types.len() - 3..],
        ["verify.passed", "run.failed", "question.asked"]
    );
    assert_eq!(view.at(), at("ship", "owner", Some("question:failed-runs")));
    assert_eq!(view.options(), ["check-again", "discard"]);
    let events = rig.bench.events(id).await;
    let failed = events.iter().rev().nth(1).unwrap();
    assert_eq!(
        serde_json::to_value(failed).unwrap()["data"],
        json!({ "stage": "ship", "runId": "merge", "reason": "Required review is missing" })
    );

    rig.answer(id, "question:failed-runs", "check-again")
        .await
        .unwrap();
    assert_eq!(
        rig.view(id).await.at(),
        at("ship", "owner", Some("result:result"))
    );
}

#[sqlx::test]
async fn a_merge_the_forge_has_not_finished_parks_the_ticket_and_is_tried_again(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let (id, pull) = rig.to_verify().await;
    let pending = ForgeError::MergePending {
        message: "the merge queue holds it".to_owned(),
    };
    rig.bench.app.merge.refuse(MergeError::Forge(pending));
    rig.verdict(id, &pull, "p1", true).await;

    let view = rig.view(id).await;
    assert_eq!(view.at(), at("ship", "agents", None));
    assert_eq!(
        view.parked.as_deref(),
        Some("Merge will be retried: the merge queue holds it")
    );
    assert_eq!(view.count("run.failed"), 0);

    rig.engine.advance(id).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.at(), at("ship", "owner", Some("result:result")));
    assert_eq!(view.parked, None);
}

#[sqlx::test]
async fn two_failed_runs_ask_the_owner_and_guidance_queues_a_run_with_a_new_fingerprint(
    pool: PgPool,
) {
    let rig = Rig::new(pool).await;
    let id = rig.fresh().await;
    for failures in 1..=2 {
        let claimed = rig.claim(BUILDER, "x").await;
        let first = rig.submit(&claimed, &json!({ "outcome": "maybe" })).await;
        let second = rig.submit(&claimed, &json!({})).await;
        assert!(matches!(first.unwrap(), SubmitResult::Retry { .. }));
        assert!(matches!(second.unwrap(), SubmitResult::Failed { .. }));
        if failures == 1 {
            assert_eq!(rig.view(id).await.at(), at("intake", "agents", None));
        }
    }
    let view = rig.view(id).await;
    assert_eq!(
        view.at(),
        at("intake", "owner", Some("question:failed-runs"))
    );
    assert_eq!(view.options(), ["retry", "retry-with-guidance", "discard"]);

    let guidance = Decision {
        note: Some(" use the API ".to_owned()),
        ..choose("question:failed-runs", "retry-with-guidance")
    };
    rig.decide(id, guidance).await.unwrap();
    assert_eq!(rig.view(id).await.at(), at("intake", "agents", None));
    let prints: Vec<String> =
        sqlx::query_scalar("SELECT fingerprint FROM stage_runs WHERE record_id = $1 ORDER BY id")
            .bind(id)
            .fetch_all(rig.pool())
            .await
            .unwrap();
    let version = read_record(rig.pool(), id).await.unwrap().version;
    let expected =
        fingerprint(&json!({ "stage": "intake", "version": version, "note": "use the API" }));
    assert_eq!(prints.last().unwrap(), &expected);
    assert!(!prints[..prints.len() - 1].contains(&expected));
    assert_eq!(rig.view(id).await.count("run.failed"), 2);
}

#[sqlx::test]
async fn a_closed_ticket_ends_its_live_run_and_waits_for_nobody(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_brief(true).await;
    rig.answer(id, "brief", "discard").await.unwrap();
    let view = rig.view(id).await;
    assert_eq!((view.waiting_on, view.card), ("nobody", None));
    assert_eq!(view.types.last().unwrap(), &"brief.discarded");
}

/// A merge the forge refuses because the base moved on, every time: it commits to `main` first.
struct MovingBase {
    forge: Arc<FakeForge>,
    attempts: AtomicUsize,
    refusals: usize,
}

#[async_trait]
impl Merge for MovingBase {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        let nth = self.attempts.fetch_add(1, Ordering::SeqCst);
        if nth >= self.refusals {
            return Ok(format!("sha-{}", target.pr));
        }
        self.forge
            .commit(REPO, "main", &format!("main-{nth}.txt"), "moved")
            .unwrap();
        Err(MergeError::NotReady("the branch is behind main".to_owned()))
    }
}

#[sqlx::test]
async fn an_advance_gives_up_after_ten_steps_and_the_next_one_goes_on(pool: PgPool) {
    let bench = Bench::new(pool).await;
    let merge = Arc::new(MovingBase {
        forge: bench.app.forge.clone(),
        attempts: AtomicUsize::new(0),
        refusals: MAX_ADVANCE_STEPS + 3,
    });
    let rig = Rig::build(
        bench,
        Wiring::Writer,
        Arc::new(Unwired),
        Some(merge.clone()),
    );
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;

    assert_eq!(merge.attempts.load(Ordering::SeqCst), MAX_ADVANCE_STEPS);
    let view = rig.view(id).await;
    assert_eq!(view.count("pull.updated"), MAX_ADVANCE_STEPS);
    assert_eq!(view.count("ship.merged"), 0);

    rig.engine.advance(id).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.count("pull.updated"), MAX_ADVANCE_STEPS + 3);
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at(), at("ship", "owner", Some("result:result")));
}

/// A merge that is pending once, then waits until the test lets it through.
struct HeldMerge {
    attempts: AtomicUsize,
    gate: Semaphore,
}

#[async_trait]
impl Merge for HeldMerge {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        if self.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            let message = "not yet".to_owned();
            return Err(ForgeError::MergePending { message }.into());
        }
        self.gate.acquire().await.unwrap().forget();
        Ok(format!("sha-{}", target.pr))
    }
}

#[sqlx::test]
async fn a_second_advance_waits_for_the_first_and_starts_from_what_it_left(pool: PgPool) {
    let merge = Arc::new(HeldMerge {
        attempts: AtomicUsize::new(0),
        gate: Semaphore::new(0),
    });
    let bench = Bench::new(pool).await;
    let rig = Rig::build(bench, Wiring::Bare, Arc::new(Unwired), Some(merge.clone()));
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;
    assert_eq!(merge.attempts.load(Ordering::SeqCst), 1);

    let advance = |engine: bauherr_server::engine::Engine| {
        tokio::spawn(async move { engine.advance(id).await })
    };
    let first = advance(rig.engine.clone());
    while merge.attempts.load(Ordering::SeqCst) < 2 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let second = advance(rig.engine.clone());
    until_blocked(rig.pool()).await;
    assert_eq!(rig.view(id).await.count("ship.merged"), 0);

    merge.gate.add_permits(2);
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert_eq!(
        merge.attempts.load(Ordering::SeqCst),
        2,
        "the second advance saw ship.merged"
    );
    let view = rig.view(id).await;
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at(), at("ship", "owner", Some("result:result")));
}
