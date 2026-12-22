#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use bauherr_core::decisions::Person;
use bauherr_core::events::AppEvent;
use bauherr_server::error::ApiError;
use bauherr_server::refine::{
    RefineResult, answer_brief_question, comment_on_mockup, retry_refinement,
};
use bauherr_server::state::LlmError;
use refine_support::{Bed, PAGE, reply};
use serde_json::{Value, json};
use sqlx::PgPool;

fn answer(id: i64) -> Value {
    json!({ "recordId": id, "decisionId": "d1", "option": "b" })
}

async fn run(
    bed: &Bed,
    person: &Person,
    action: &str,
    raw: &Value,
) -> Result<RefineResult, ApiError> {
    let (state, engine, actor) = (bed.state(), &bed.rig.engine, bed.actor(person));
    match action {
        "answer" => answer_brief_question(state, engine, &actor, raw).await,
        "pin" => comment_on_mockup(state, engine, &actor, raw).await,
        _ => retry_refinement(state, engine, &actor, raw).await,
    }
}

#[sqlx::test]
async fn an_answered_question_runs_a_turn_and_the_page_gets_an_empty_result(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    bed.llm().answer(reply(&json!({ "status": "done" })));
    let result = run(&bed, &bed.owner(), "answer", &answer(id))
        .await
        .unwrap();
    assert_eq!(result, RefineResult::default());
    assert_eq!(serde_json::to_value(&result).unwrap(), json!({}));
    assert_eq!(bed.view(id).await.turns.len(), 1);
}

#[sqlx::test]
async fn a_failed_turn_is_told_as_failed_and_retry_runs_it_again(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    bed.llm()
        .fail(LlmError::ModelUnavailable("down".to_owned()));
    let result = run(&bed, &bed.owner(), "answer", &answer(id))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({ "failed": true })
    );

    let failed = bed.view(id).await.failed[0].id;
    bed.llm().answer(reply(&json!({ "status": "done" })));
    let retry = json!({ "recordId": id, "failedId": failed });
    let result = run(&bed, &bed.owner(), "retry", &retry).await.unwrap();
    assert_eq!(result, RefineResult::default());
    assert!(bed.view(id).await.failed.is_empty());

    let again = run(&bed, &bed.owner(), "retry", &retry).await.unwrap();
    assert_eq!(
        again.error.as_deref(),
        Some("That refinement already went through: reload the page.")
    );
}

#[sqlx::test]
async fn a_refusal_is_a_sentence_and_input_that_does_not_fit_is_a_missing_ticket(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let stranger = Person {
        workspace_ids: vec![bed.workspace() + 1],
        ..bed.owner()
    };
    let refused = run(&bed, &stranger, "answer", &answer(id)).await.unwrap();
    assert_eq!(
        refused.error,
        Some(format!(
            "Person {} may not decide on record {id}: ask a Bauherr of it.",
            stranger.id
        ))
    );
    let both = json!({ "recordId": id, "decisionId": "d1", "option": "a", "own": "x" });
    for (action, raw) in [
        ("answer", both),
        (
            "answer",
            json!({ "recordId": 0, "decisionId": "d1", "option": "a" }),
        ),
        (
            "pin",
            json!({ "recordId": id, "attachment": 1, "x": 101, "y": 1, "text": "t" }),
        ),
        ("retry", json!({ "recordId": id })),
    ] {
        let error = run(&bed, &bed.owner(), action, &raw).await.unwrap_err();
        assert!(matches!(error, ApiError::NotFound), "{action}");
    }
    let missing = json!({ "recordId": 999_999, "decisionId": "d1", "option": "a" });
    let error = run(&bed, &bed.owner(), "answer", &missing)
        .await
        .unwrap_err();
    assert!(matches!(error, ApiError::NotFound));
    assert!(bed.llm().calls().is_empty());
}

#[sqlx::test]
async fn an_answer_that_changes_the_ticket_sends_the_brief_back(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let body = json!({ "status": "rewrite", "reply": "That changes the whole goal." });
    bed.llm().answer(reply(&body));
    let result = run(&bed, &bed.owner(), "answer", &answer(id))
        .await
        .unwrap();
    assert_eq!(result, RefineResult::default());

    let events = bed.events(id).await;
    let notes: Vec<&str> = events
        .iter()
        .filter_map(|stored| match &stored.event {
            AppEvent::BriefChangesRequested { note } => Some(note.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        ["The owner answered in a way that changes the ticket: That changes the whole goal."]
    );
    assert_eq!(bed.rig.view(id).await.at(), ("brief", "agents", None));
}

#[sqlx::test]
async fn a_pin_comment_runs_a_turn_through_the_action(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let run_id: i64 = sqlx::query_scalar(
        "SELECT id FROM stage_runs WHERE record_id = $1 AND stage = 'brief' ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(bed.pool())
    .await
    .unwrap();
    let attachment: i64 = sqlx::query_scalar(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           byte_size, content, token_hash, lease_hash, expires_at)
         VALUES ($1, $2, $3, 'brief', 'mockup', 'Page', 'text/html', 10, $4, 'seed', 'seed', now())
         RETURNING id",
    )
    .bind(bed.workspace())
    .bind(id)
    .bind(run_id)
    .bind(PAGE.as_bytes())
    .fetch_one(bed.pool())
    .await
    .unwrap();
    bed.llm().answer(reply(&json!({ "status": "done" })));
    let pin =
        json!({ "recordId": id, "attachment": attachment, "x": 10, "y": 20.5, "text": "Here?" });
    let result = run(&bed, &bed.owner(), "pin", &pin).await.unwrap();
    assert_eq!(result, RefineResult::default());
    assert_eq!(
        bed.llm().calls()[0].turns[0].content,
        "Comment on mockup pin 1 (at 10 % across, 20.5 % down): Here?"
    );
}
