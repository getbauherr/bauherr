#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::decisions::Person;
use bauherr_core::retro::prompt::{MessageRole, OPEN_LINE, RETRY_LINE};
use bauherr_core::retro::schema::RetroError;
use bauherr_server::retro::converse::{
    accept_proposal, prepare_opening, send_message, start_retro,
};
use bauherr_server::retro::store::{load_retro, messages_of, retros_of_product, unopened_retro};
use bauherr_server::retro::{Error, Who};
use bauherr_server::state::{ChatRole, LlmError, Tier};
use bauherr_server::store::memory::{DocumentReason, DocumentTarget, save_document};
use common::{World, event};
use retro_support::{Model, Rig, ago};
use serde_json::{Value, json};
use sqlx::PgPool;

fn reply(agreed: &[&str]) -> String {
    json!({
        "message": "A first point.",
        "proposals": [{
            "id": "p1", "level": "product", "title": "Mockup first", "cause": "", "evidence": [],
            "confidence": "high", "change": { "section": "Brief", "remove": null, "add": "- Mockup." }
        }],
        "agreed": agreed
    })
    .to_string()
}

fn refusal(error: &Error) -> &str {
    match error {
        Error::Retro(RetroError::Invalid(text) | RetroError::NotFound(text)) => text,
        other => panic!("not a retro refusal: {other}"),
    }
}

#[sqlx::test]
async fn an_unreadable_answer_is_asked_for_once_more(pool: PgPool) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    rig.app.llm.answer("Sure! Here you go.");
    rig.app.llm.answer(format!("Here: {}", reply(&[])));
    prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap();
    let calls = rig.app.llm.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0].system.as_str(), calls[0].tier),
        ("skill", Tier::Standard)
    );
    assert_eq!(calls[0].workspace_id, rig.workspace());
    assert_eq!(calls[0].turns.len(), 1);
    assert!(
        calls[0].turns[0]
            .content
            .starts_with(&format!("{OPEN_LINE}\n{{"))
    );
    let again = &calls[1].turns;
    assert_eq!(again.len(), 3);
    assert_eq!(
        (again[1].role, again[1].content.as_str()),
        (ChatRole::Assistant, "Sure! Here you go.")
    );
    assert_eq!(
        (again[2].role, again[2].content.as_str()),
        (ChatRole::User, RETRY_LINE)
    );
    let messages = messages_of(rig.pool(), id).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].body, "A first point.");
}

#[sqlx::test]
async fn a_second_unreadable_answer_stops_with_a_sentence_and_stores_nothing(pool: PgPool) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    rig.app.llm.answer("no");
    rig.app.llm.answer("{\"message\": \"\"}");
    let error = prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert_eq!(
        refusal(&error),
        "The factory answered in a form I could not read."
    );
    assert_eq!(rig.app.llm.calls().len(), 2);
    assert!(messages_of(rig.pool(), id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn a_model_that_does_not_answer_is_not_retried_and_reads_as_a_sentence(pool: PgPool) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    rig.app.llm.fail(LlmError::ModelNotConnected(
        "This Workspace has no gateway key yet.".to_owned(),
    ));
    let error = prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert_eq!(rig.app.llm.calls().len(), 1);
    assert_eq!(
        error.into_action().unwrap(),
        "This Workspace has no gateway key yet."
    );
}

#[sqlx::test]
async fn the_opening_turn_carries_the_documents_the_notes_and_the_instruction_files(pool: PgPool) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let target = DocumentTarget::Product {
        workspace: rig.workspace(),
        product: rig.world.product,
    };
    let mut conn = rig.pool().acquire().await.unwrap();
    save_document(
        &mut conn,
        &rig.person("bauherr"),
        target,
        "## Brief\n- Be short.\n",
        DocumentReason::Edited,
    )
    .await
    .unwrap();
    drop(conn);
    event(
        rig.pool(),
        rig.workspace(),
        rig.outlier,
        ago(6),
        "question.asked",
        "agent",
        &json!({ "text": "Which one?", "option": "A" }),
    )
    .await;
    rig.app
        .forge
        .commit("acme/app", "main", "AGENTS.md", &"x".repeat(5000))
        .unwrap();
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    rig.app.llm.answer(reply(&[]));
    prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap();
    let first = rig.app.llm.calls()[0].turns[0].content.clone();
    let context: Value = serde_json::from_str(&first[first.find('\n').unwrap() + 1..]).unwrap();
    assert_eq!(context["label"], "last ten days");
    assert_eq!(
        context["documents"],
        json!({ "factory": "", "workspace": "", "product": "## Brief\n- Be short.\n" })
    );
    let notes = context["notes"].as_array().unwrap();
    assert!(notes.iter().any(|note| note["recordId"] == rig.outlier
        && note["type"] == "question.asked"
        && note["note"] == "Which one? | A"));
    assert_eq!(context["files"]["AGENTS.md"].as_str().unwrap().len(), 4000);
    assert!(context["files"].get("CLAUDE.md").is_none());
}

#[sqlx::test]
async fn a_reply_agrees_only_to_proposals_that_exist_and_the_model_sees_the_whole_talk(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    rig.app.llm.answer(reply(&[]));
    prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap();
    rig.app.llm.answer(reply(&["p1", "ghost", "p1"]));
    send_message(&rig.state, &rig.bauherr(), id, "  Yes, do it.  ")
        .await
        .unwrap();
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.agreed, ["p1"]);
    let turns = &rig.app.llm.calls()[1].turns;
    let seen: Vec<_> = turns
        .iter()
        .map(|turn| (turn.role, turn.content.as_str()))
        .collect();
    assert_eq!(seen[2], (ChatRole::User, "Yes, do it."));
    assert_eq!(seen[1].0, ChatRole::Assistant);
    assert!(seen[1].1.starts_with("{\"message\":\"A first point.\""));
    let messages = messages_of(rig.pool(), id).await.unwrap();
    assert_eq!(
        messages.iter().map(|m| m.role).collect::<Vec<_>>(),
        [
            MessageRole::Assistant,
            MessageRole::Owner,
            MessageRole::Assistant
        ]
    );
}

#[sqlx::test]
async fn an_empty_answer_is_refused_before_anything_is_stored(pool: PgPool) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let error = send_message(&rig.state, &rig.bauherr(), id, " \n ")
        .await
        .unwrap_err();
    assert_eq!(refusal(&error), "Write an answer first.");
    assert!(messages_of(rig.pool(), id).await.unwrap().is_empty());
    assert!(rig.app.llm.calls().is_empty());
}

#[sqlx::test]
async fn only_a_bauherr_of_the_workspace_holds_a_retro(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let beta = World::seed(rig.pool(), "beta").await;
    let stranger = Who {
        person: Person {
            id: "b2".into(),
            role: "bauherr".into(),
            workspace_ids: vec![beta.workspace],
            name: None,
        },
        workspace: rig.workspace(),
    };
    let owner = rig.who("product-owner");
    for who in [&stranger, &owner] {
        let error = start_retro(&rig.state, who, &rig.input())
            .await
            .unwrap_err();
        assert_eq!(
            refusal(&error),
            "Only a Bauherr of this Workspace holds a Retro."
        );
        let error = accept_proposal(&rig.state, who, id, "p1")
            .await
            .unwrap_err();
        assert_eq!(
            refusal(&error),
            "Only a Bauherr of this Workspace holds a Retro."
        );
    }
}

#[sqlx::test]
async fn a_retro_of_another_workspace_does_not_exist(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let beta = World::seed(rig.pool(), "beta").await;
    let there = Who {
        person: Person {
            id: "b2".into(),
            role: "bauherr".into(),
            workspace_ids: vec![beta.workspace],
            name: None,
        },
        workspace: beta.workspace,
    };
    let error = prepare_opening(&rig.state, &there, id).await.unwrap_err();
    assert_eq!(refusal(&error), "This Retro does not exist.");
    assert!(
        load_retro(rig.pool(), beta.workspace, id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        unopened_retro(
            rig.pool(),
            beta.workspace,
            rig.world.product,
            "last ten days"
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        retros_of_product(rig.pool(), beta.workspace, rig.world.product)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        retros_of_product(rig.pool(), rig.workspace(), rig.world.product)
            .await
            .unwrap()
            .len(),
        1
    );
}
