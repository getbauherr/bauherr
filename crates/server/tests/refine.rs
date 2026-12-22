#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use std::sync::Arc;

use bauherr_core::decisions::DecisionError;
use bauherr_core::events::{AppEvent, RefineStatus};
use bauherr_core::refine::{AnswerInput, message_of, retry_from};
use bauherr_forge::ForgeRead;
use bauherr_server::engine::{Decision, Unwired};
use bauherr_server::refine::{
    RefineError, RefineOutcome, TurnInput, answer_decision, mirror_refined, refine_turn,
    retry_source,
};
use bauherr_server::state::{Llm, LlmError};
use bauherr_server::store::records::read_record;
use common::REPO;
use engine_support::{BUILDER, Wiring, brief};
use refine_support::{Bed, ask, reply};
use serde_json::json;
use sqlx::PgPool;

fn refined(status: RefineStatus) -> RefineOutcome {
    RefineOutcome::Refined {
        status,
        note: "Noted.".to_owned(),
    }
}

#[sqlx::test]
async fn an_answer_is_stored_the_patch_applied_and_the_next_question_asked(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let patch = json!({
        "criteria": { "change": [{ "id": "c1", "text": "The list shows all its rows" }], "remove": ["c3"] },
        "plan": { "add": ["Show the progress"] },
    });
    let mut body = ask();
    body["patch"] = patch;
    body["refs"] = json!(["c1"]);

    assert_eq!(bed.refine(id, &body).await, refined(RefineStatus::Ask));

    let record = read_record(bed.pool(), id).await.unwrap().record;
    let ids: Vec<&str> = record.criteria.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["c1", "c2"]);
    assert_eq!(record.criteria[0].text, "The list shows all its rows");
    assert_eq!(record.plan.steps, ["fix the query", "Show the progress"]);
    let (answered, asked) = (&record.decisions[0], &record.decisions[1]);
    assert_eq!(answered.answer.as_deref(), Some("b"));
    assert_eq!(
        answered.by,
        Some(bauherr_core::record::schema::DecidedBy::Owner)
    );
    assert_eq!(
        (
            asked.id.as_str(),
            asked.part.as_deref(),
            asked.recommended.as_str()
        ),
        ("d2", Some("risk"), "b")
    );
    assert_eq!(asked.why.as_deref(), Some("Risk is a one-way door."));
    assert_eq!(
        asked.options[1].preview.as_deref(),
        Some("An extra switch.")
    );

    let view = bed.view(id).await;
    assert_eq!(view.turns.len(), 1);
    assert_eq!(view.turns[0].owner.text, "B");
    assert_eq!(view.turns[0].reply, "Noted.");
    assert_eq!(view.turns[0].refs, ["c1", "step2"]);
    assert_eq!(
        view.changes,
        ["Changed: C1", "Removed: C3", "Added: Plan step 2"]
    );
}

#[sqlx::test]
async fn nothing_is_asked_when_the_model_finds_nothing_more(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let body = json!({ "status": "done", "topics": ["still a topic"] });
    assert_eq!(bed.refine(id, &body).await, refined(RefineStatus::Done));
    assert_eq!(
        read_record(bed.pool(), id)
            .await
            .unwrap()
            .record
            .decisions
            .len(),
        1
    );
    assert_eq!(bed.view(id).await.topics, Some(Vec::new()));
}

#[sqlx::test]
async fn no_question_is_added_while_another_one_is_open(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let mut two = brief(true);
    let first = two["decisions"][0].clone();
    two["decisions"] = json!([first.clone(), first]);
    let id = bed.rig.fresh().await;
    bed.rig
        .accepted(id, BUILDER, &engine_support::intake())
        .await;
    bed.rig.accepted(id, BUILDER, &two).await;

    let from = bed.answer(id).await;
    bed.llm().answer(reply(&ask()));
    let outcome = bed.turn(id, from).await;

    assert_eq!(outcome, refined(RefineStatus::Ask));
    let record = read_record(bed.pool(), id).await.unwrap().record;
    assert_eq!(record.decisions.len(), 2);
}

#[sqlx::test]
async fn a_model_that_fails_keeps_the_answer_and_retry_runs_it_again(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let from = bed.answer(id).await;
    bed.llm()
        .fail(LlmError::ModelUnavailable("gateway down".to_owned()));
    assert_eq!(
        bed.turn(id, from).await,
        RefineOutcome::Failed {
            reason: "gateway down".to_owned()
        }
    );
    let record = read_record(bed.pool(), id).await.unwrap().record;
    assert_eq!(record.decisions[0].answer.as_deref(), Some("b"));
    assert!(bed.kinds(id).await.contains(&"brief.refine-failed"));

    let failed = bed.view(id).await.failed;
    let source = retry_source(bed.pool(), &bed.owner(), id, failed[0].id)
        .await
        .unwrap();
    bed.llm().answer(reply(&json!({ "status": "done" })));
    assert_eq!(bed.turn(id, source).await, refined(RefineStatus::Done));
    assert!(bed.view(id).await.failed.is_empty());
}

#[sqlx::test]
async fn a_turn_is_unreachable_only_when_no_model_is_connected(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let from = bed.answer(id).await;
    let down = LlmError::ModelNotConnected("The model gateway is not set up.".to_owned());
    bed.llm().fail(down);
    bed.turn(id, from).await;
    assert!(bed.view(id).await.failed[0].unreachable);

    let other = bed.brief().await;
    let from = bed.answer(other).await;
    bed.llm()
        .fail(LlmError::ModelUnavailable("timeout".to_owned()));
    bed.turn(other, from).await;
    assert!(!bed.view(other).await.failed[0].unreachable);
}

#[sqlx::test]
async fn an_own_answer_that_is_a_question_goes_to_the_model_and_its_reply_is_stored(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let asked = "What is the executor step?";
    let input = AnswerInput {
        own: Some(asked.to_owned()),
        option: None,
        ..bed.answer_input(id, "b").await
    };
    let now = bed.state().clock.now();
    let from = answer_decision(bed.pool(), &bed.owner(), &input, now)
        .await
        .unwrap();
    assert_eq!(
        message_of(&from),
        format!("My question, not an answer, at question d1: {asked}")
    );
    let body =
        json!({ "reply": "It is the stage where a session builds the change.", "status": "done" });
    bed.llm().answer(reply(&body));
    bed.turn(id, from).await;

    assert!(bed.llm().calls()[0].turns[0].content.contains(asked));
    let turn = &bed.view(id).await.turns[0];
    assert_eq!(turn.owner.text, asked);
    assert_eq!(
        turn.reply,
        "It is the stage where a session builds the change."
    );
}

#[sqlx::test]
async fn a_patch_naming_a_missing_criterion_is_a_failed_turn_that_changes_nothing(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let body = json!({ "status": "done", "patch": { "criteria": { "remove": ["c9"] } } });
    let outcome = bed.refine(id, &body).await;
    assert_eq!(
        outcome,
        RefineOutcome::Failed {
            reason: "c9 is not a criterion of this Brief: name an existing criterion.".to_owned()
        }
    );
    let record = read_record(bed.pool(), id).await.unwrap().record;
    assert_eq!(record.criteria.len(), 3);
    assert_eq!(bed.view(id).await.failed.len(), 1);
}

#[sqlx::test]
async fn an_answer_that_is_not_json_is_a_failed_turn(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let from = bed.answer(id).await;
    bed.llm().answer("I think so.");
    assert!(matches!(
        bed.turn(id, from).await,
        RefineOutcome::Failed { .. }
    ));
    assert_eq!(bed.view(id).await.failed.len(), 1);
}

#[sqlx::test]
async fn a_reason_is_cut_to_300_characters_and_never_empty(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let from = bed.answer(id).await;
    bed.llm().fail(LlmError::ModelUnavailable("x".repeat(400)));
    let RefineOutcome::Failed { reason } = bed.turn(id, from.clone()).await else {
        panic!("a failed turn");
    };
    assert_eq!(reason.len(), 300);
    bed.llm().fail(LlmError::ModelUnavailable("  ".to_owned()));
    let RefineOutcome::Failed { reason } = bed.turn(id, from).await else {
        panic!("a failed turn");
    };
    assert_eq!(reason, "unknown error");
}

struct Meddling {
    inner: Arc<dyn Llm>,
    pool: PgPool,
    record: i64,
}

#[async_trait::async_trait]
impl Llm for Meddling {
    async fn complete(
        &self,
        workspace_id: i64,
        tier: bauherr_server::state::Tier,
        system: &str,
        turns: &[bauherr_server::state::ChatTurn],
    ) -> Result<String, LlmError> {
        let stored = read_record(&self.pool, self.record).await.unwrap();
        let patch = bauherr_server::store::records::PatchInput {
            expected_version: stored.version,
            writes: vec![bauherr_core::record::schema::RecordField::Handoff],
            patch: bauherr_core::record::guard::RecordPatch {
                handoff: Some("someone else".to_owned()),
                ..Default::default()
            },
            by: bauherr_core::record::guard::PatchBy {
                stage: bauherr_core::events::Stage::Brief,
                run_id: "owner".to_owned(),
            },
        };
        let mut conn = self.pool.acquire().await.unwrap();
        bauherr_server::store::records::patch_record(&mut conn, self.record, patch)
            .await
            .unwrap();
        self.inner.complete(workspace_id, tier, system, turns).await
    }
}

#[sqlx::test]
async fn a_record_that_changed_during_the_turn_makes_it_a_failed_turn(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let from = bed.answer(id).await;
    let meddling = Meddling {
        inner: bed.state().llm.clone(),
        pool: bed.pool().clone(),
        record: id,
    };
    bed.llm().answer(reply(
        &json!({ "status": "done", "patch": { "goal": "Another goal." } }),
    ));
    let input = TurnInput {
        workspace: bed.workspace(),
        record_id: id,
        from,
    };
    let outcome = refine_turn(bed.pool(), &meddling, &input).await.unwrap();
    assert_eq!(
        outcome,
        RefineOutcome::Failed {
            reason: format!("Record {id} changed while the factory thought: try again.")
        }
    );
    let record = read_record(bed.pool(), id).await.unwrap().record;
    assert_eq!(record.goal, "Show the rows in the list");
    assert_eq!(bed.view(id).await.failed.len(), 1);
}

#[sqlx::test]
async fn an_answer_to_a_question_that_is_not_open_is_refused(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    bed.answer(id).await;
    let input = bed.answer_input(id, "b").await;
    let now = bed.state().clock.now();
    let error = answer_decision(bed.pool(), &bed.owner(), &input, now)
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "d1 is not an open question of this Brief: reload the page."
    );
    assert!(matches!(
        error,
        RefineError::Decision(DecisionError::InvalidDecision(_))
    ));
}

#[sqlx::test]
async fn answers_are_refused_for_a_stranger_a_wrong_option_and_a_ticket_without_a_brief_card(
    pool: PgPool,
) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let now = bed.state().clock.now();
    let stranger = bauherr_core::decisions::Person {
        workspace_ids: vec![bed.workspace() + 1],
        ..bed.owner()
    };
    let input = bed.answer_input(id, "b").await;
    let refused = |result: Result<_, RefineError>| result.err().unwrap().to_string();
    let by_stranger = answer_decision(bed.pool(), &stranger, &input, now).await;
    assert_eq!(
        refused(by_stranger),
        format!(
            "Person {} may not decide on record {id}: ask a Bauherr of it.",
            stranger.id
        )
    );
    let wrong = bed.answer_input(id, "z").await;
    let by_owner = answer_decision(bed.pool(), &bed.owner(), &wrong, now).await;
    assert_eq!(
        refused(by_owner),
        "z is not an option of d1: pick one of its options."
    );
    let fresh = bed.rig.fresh().await;
    let input = bed.answer_input(fresh, "a").await;
    let waiting = answer_decision(bed.pool(), &bed.owner(), &input, now).await;
    assert_eq!(
        refused(waiting),
        "The ticket is not waiting on a Brief decision: reload the page."
    );
    let source = retry_from(&[], 1).unwrap_err().to_string();
    assert_eq!(
        source,
        "That refinement already went through: reload the page."
    );
}

#[sqlx::test]
async fn the_refined_brief_is_approved_and_the_ticket_moves_on_to_build(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    bed.refine(
        id,
        &json!({ "status": "done", "patch": { "goal": "A sharper goal." } }),
    )
    .await;
    let seq = bed.rig.seq(id).await;
    let approve = Decision {
        ask: "brief".to_owned(),
        choice: "approve".to_owned(),
        seq,
        ..Decision::default()
    };
    bed.rig
        .engine
        .decide(id, &bed.owner(), &approve)
        .await
        .unwrap();
    let stored = read_record(bed.pool(), id).await.unwrap();
    assert_eq!(stored.stage.as_str(), "build");
    assert_eq!(stored.record.goal, "A sharper goal.");
}

async fn status_comments(bed: &Bed) -> Vec<String> {
    let forge = &bed.rig.bench.app.forge;
    let number = forge.issues(REPO).last().unwrap().number;
    let comments = forge.list_issue_comments(REPO, number, None).await.unwrap();
    comments.into_iter().map(|c| c.body).collect()
}

#[sqlx::test]
async fn a_brief_that_came_back_shows_its_refined_goal_in_the_status_comment(pool: PgPool) {
    let bed = Bed::wired(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = bed.rig.to_brief(false).await;
    bed.rig.claim(BUILDER, "x").await;
    let back = Decision {
        ask: "working".to_owned(),
        choice: "back-to-brief".to_owned(),
        note: Some("Redo it".to_owned()),
        ..Decision::default()
    };
    bed.rig.decide(id, back).await.unwrap();
    bed.rig.accepted(id, BUILDER, &brief(true)).await;
    bed.refine(
        id,
        &json!({ "status": "done", "patch": { "goal": "A sharper goal." } }),
    )
    .await;
    mirror_refined(bed.pool(), &bed.rig.engine, id)
        .await
        .unwrap();
    let bodies = status_comments(&bed).await;
    assert!(
        bodies.iter().any(|body| body.contains("A sharper goal.")),
        "{bodies:?}"
    );
}

#[sqlx::test]
async fn nothing_goes_to_the_forge_while_the_first_brief_is_still_refined(pool: PgPool) {
    let bed = Bed::wired(pool, Wiring::Writer, Arc::new(Unwired)).await;
    let id = bed.brief().await;
    bed.refine(
        id,
        &json!({ "status": "done", "patch": { "goal": "A sharper goal." } }),
    )
    .await;
    mirror_refined(bed.pool(), &bed.rig.engine, id)
        .await
        .unwrap();
    let bodies = status_comments(&bed).await;
    assert!(!bodies.iter().any(|body| body.contains("A sharper goal.")));
}

#[sqlx::test]
async fn the_event_of_a_turn_carries_what_the_page_shows(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let mut body = ask();
    body["topics"] = json!(["risk"]);
    bed.refine(id, &body).await;
    let events = bed.events(id).await;
    let AppEvent::BriefRefined {
        status,
        topics,
        asked,
        mockup,
        ..
    } = &events.last().unwrap().event
    else {
        panic!("a refined event");
    };
    assert_eq!(
        (*status, topics.as_slice(), asked.as_deref(), *mockup),
        (
            RefineStatus::Ask,
            ["risk".to_owned()].as_slice(),
            Some("d2"),
            None
        )
    );
}
