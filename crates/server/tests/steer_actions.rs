#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod refine_support;
mod writer_support;

use bauherr_core::decisions::Person;
use bauherr_server::conversations::store::list_messages;
use bauherr_server::error::ApiError;
use bauherr_server::steer::{
    SteerOutcome, UNDONE_NOTE, find_steer_conversation, note_undone, steer_ticket,
};
use refine_support::Bed;
use serde_json::json;
use sqlx::PgPool;

fn stranger(bed: &Bed) -> Person {
    Person {
        workspace_ids: vec![bed.workspace() + 1],
        ..bed.owner()
    }
}

#[sqlx::test]
async fn the_owner_steers_and_gets_the_outcome_in_the_result(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    bed.llm()
        .answer(json!({ "say": "It is open.", "tool": "answer" }).to_string());
    let result = steer_ticket(
        bed.state(),
        &bed.owner(),
        bed.workspace(),
        id,
        "  what now?  ",
    )
    .await
    .unwrap();
    assert_eq!(result.outcome, Some(SteerOutcome::Answer));
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({ "outcome": { "kind": "answer" } })
    );
    assert_eq!(bed.llm().calls()[0].turns[0].content, "what now?");
}

#[sqlx::test]
async fn nobody_else_steers_a_ticket_and_input_that_does_not_fit_is_a_missing_ticket(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    let (state, owner, workspace) = (bed.state(), bed.owner(), bed.workspace());
    let long = "x".repeat(10_001);
    let cases = [
        steer_ticket(state, &stranger(&bed), workspace, id, "hi").await,
        steer_ticket(state, &owner, workspace + 1, id, "hi").await,
        steer_ticket(state, &owner, workspace, 999_999, "hi").await,
        steer_ticket(state, &owner, workspace, id, "   ").await,
        steer_ticket(state, &owner, workspace, id, &long).await,
        steer_ticket(state, &owner, workspace, 0, "hi").await,
    ];
    for case in cases {
        assert!(matches!(case.unwrap_err(), ApiError::NotFound));
    }
    assert!(bed.llm().calls().is_empty());
    let ten_thousand = "x".repeat(10_000);
    bed.llm().answer("ok");
    steer_ticket(state, &owner, workspace, id, &ten_thousand)
        .await
        .unwrap();
}

#[sqlx::test]
async fn an_undone_proposal_leaves_a_note_in_the_chat(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let id = bed.brief().await;
    note_undone(bed.state(), &bed.owner(), bed.workspace(), id)
        .await
        .unwrap();
    let conversation = find_steer_conversation(bed.pool(), bed.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    let mut conn = bed.pool().acquire().await.unwrap();
    let messages = list_messages(&mut conn, conversation).await.unwrap();
    assert_eq!(
        messages
            .iter()
            .map(|m| (m.role.as_str(), m.text.as_str()))
            .collect::<Vec<_>>(),
        [("assistant", UNDONE_NOTE)]
    );
    let refused = note_undone(bed.state(), &stranger(&bed), bed.workspace(), id).await;
    assert!(matches!(refused.unwrap_err(), ApiError::NotFound));
    let missing = note_undone(bed.state(), &bed.owner(), bed.workspace(), -1).await;
    assert!(matches!(missing.unwrap_err(), ApiError::NotFound));
}
