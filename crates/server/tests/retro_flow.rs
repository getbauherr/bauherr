#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::retro::memory::{MemoryStage, parts_for};
use bauherr_core::retro::prompt::MessageRole;
use bauherr_core::retro::schema::{Decision, Level, RetroError, RetroState};
use bauherr_server::retro::Error;
use bauherr_server::retro::apply::apply_retro;
use bauherr_server::retro::converse::{
    accept_proposal, prepare_opening, send_message, start_retro,
};
use bauherr_server::retro::outcome::{build_outcome, decide_change, edit_change};
use bauherr_server::retro::store::{load_retro, messages_of, save_agreed};
use bauherr_server::store::memory::{
    DocumentReason, DocumentScope, DocumentTarget, MemoryPart, document_versions, read_document,
    select_document_parts,
};
use retro_support::{Model, Rig};
use serde_json::json;
use sqlx::PgPool;

async fn begin(rig: &Rig) -> i64 {
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    prepare_opening(&rig.state, &rig.bauherr(), id)
        .await
        .unwrap();
    id
}

fn product_doc(rig: &Rig) -> DocumentTarget {
    DocumentTarget::Product {
        workspace: rig.workspace(),
        product: rig.world.product,
    }
}

#[sqlx::test]
async fn starts_at_once_without_asking_the_model_and_a_second_start_opens_the_same_retro(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Scripted).await;
    let first = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let second = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    assert_eq!(first, second);
    assert!(rig.app.llm.calls().is_empty());
    assert!(messages_of(rig.pool(), first).await.unwrap().is_empty());
}

#[sqlx::test]
async fn writes_the_opening_message_once_however_often_it_is_prepared(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let (who, other) = (rig.bauherr(), rig.bauherr());
    let (a, b) = tokio::join!(
        prepare_opening(&rig.state, &who, id),
        prepare_opening(&rig.state, &other, id)
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(messages_of(rig.pool(), id).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn starts_a_new_retro_once_the_earlier_one_has_its_opening(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let first = begin(&rig).await;
    let second = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    assert_ne!(first, second);
}

#[sqlx::test]
async fn holds_the_figures_the_far_off_ticket_and_a_proposal_with_its_evidence(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    let opening = retro.opening.unwrap();
    assert!(
        opening
            .figures
            .iter()
            .any(|figure| figure.key == "verifyRoundsPerTicket")
    );
    let off: Vec<i64> = opening
        .tickets
        .iter()
        .map(|ticket| ticket.record_id)
        .collect();
    assert_eq!(off, [rig.outlier]);
    assert_eq!(opening.tickets[0].title, "The outlier");
    let messages = messages_of(rig.pool(), id).await.unwrap();
    assert_eq!(messages[0].role, MessageRole::Assistant);
    let proposal = &messages[0].parts.as_ref().unwrap().proposals[0];
    assert_eq!(proposal.level, Level::Product);
    assert_eq!(proposal.evidence, [rig.outlier]);
}

#[sqlx::test]
async fn collects_accepted_proposals_and_points_agreed_in_conversation(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    accept_proposal(&rig.state, &rig.bauherr(), id, "p1")
        .await
        .unwrap();
    send_message(&rig.state, &rig.bauherr(), id, "The mockup rule is right.")
        .await
        .unwrap();
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.agreed, ["p1", "p2"]);
    let roles: Vec<_> = messages_of(rig.pool(), id)
        .await
        .unwrap()
        .iter()
        .map(|m| m.role)
        .collect();
    assert_eq!(
        roles,
        [
            MessageRole::Assistant,
            MessageRole::Owner,
            MessageRole::Assistant
        ]
    );
}

#[sqlx::test]
async fn refuses_a_proposal_that_was_never_made(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    let error = accept_proposal(&rig.state, &rig.bauherr(), id, "nope")
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Retro(RetroError::Invalid(text)) if text.contains("does not exist"))
    );
}

async fn agree_all(rig: &Rig, id: i64) {
    send_message(&rig.state, &rig.bauherr(), id, "ok")
        .await
        .unwrap();
    save_agreed(rig.pool(), id, &["p1".to_owned(), "p2".to_owned()])
        .await
        .unwrap();
}

#[sqlx::test]
async fn saves_exactly_the_edited_text_as_a_retro_version_that_the_next_brief_run_gets(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    agree_all(&rig, id).await;
    let who = rig.bauherr();
    let outcome = build_outcome(rig.pool(), &who, id).await.unwrap();
    let product = outcome
        .documents
        .iter()
        .find(|d| d.scope.as_str() == "product")
        .unwrap();
    assert_eq!(
        product
            .changes
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["p1"]
    );
    decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap();
    decide_change(rig.pool(), &who, id, "p2", Decision::Discard)
        .await
        .unwrap();
    edit_change(
        rig.pool(),
        &who,
        id,
        "p1",
        "- Edited by the owner: mockup first.",
    )
    .await
    .unwrap();
    apply_retro(&rig.state, &rig.writer, &who, id)
        .await
        .unwrap();
    let target = product_doc(&rig);
    assert_eq!(
        read_document(rig.pool(), target).await.unwrap(),
        "## Brief\n- Edited by the owner: mockup first.\n"
    );
    assert_eq!(
        document_versions(rig.pool(), target).await.unwrap()[0].reason,
        DocumentReason::Retro
    );
    let workspace = DocumentTarget::Workspace {
        workspace: rig.workspace(),
    };
    assert!(
        document_versions(rig.pool(), workspace)
            .await
            .unwrap()
            .is_empty()
    );
    let parts = select_document_parts(rig.pool(), rig.workspace(), rig.world.product, |body| {
        parts_for(body, MemoryStage::Brief)
    })
    .await
    .unwrap();
    assert_eq!(
        parts,
        [MemoryPart {
            scope: DocumentScope::Product,
            text: "- Edited by the owner: mockup first.".to_owned()
        }]
    );
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.state, RetroState::Applied);
}

#[sqlx::test]
async fn waits_while_a_change_is_undecided_and_says_so(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    agree_all(&rig, id).await;
    build_outcome(rig.pool(), &rig.bauherr(), id).await.unwrap();
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Retro(RetroError::Undecided(text)) if text == "Keep or discard every change first.")
    );
}

#[sqlx::test]
async fn needs_an_admin_for_a_factory_change_and_writes_nothing_without_one(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = begin(&rig).await;
    save_agreed(rig.pool(), id, &[]).await.unwrap();
    send_message(&rig.state, &rig.bauherr(), id, "ok")
        .await
        .unwrap();
    build_outcome(rig.pool(), &rig.bauherr(), id).await.unwrap();
    let factory = json!({
        "scope": "factory", "base": "",
        "changes": [{ "id": "x", "title": "t", "section": "Build", "remove": null, "add": "- f", "decision": "keep" }]
    });
    sqlx::query(
        "UPDATE retros SET outcome = jsonb_set(outcome, '{documents,0}', $2) WHERE id = $1",
    )
    .bind(id)
    .bind(&factory)
    .execute(rig.pool())
    .await
    .unwrap();
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert!(matches!(
        &error,
        Error::Retro(RetroError::NotAllowedToChangeMemory(_))
    ));
    assert!(
        document_versions(rig.pool(), DocumentTarget::Factory)
            .await
            .unwrap()
            .is_empty()
    );
    for change in ["x", "p2"] {
        let value = if change == "x" {
            Decision::Keep
        } else {
            Decision::Discard
        };
        decide_change(rig.pool(), &rig.bauherr(), id, change, value)
            .await
            .unwrap();
    }
    apply_retro(&rig.state, &rig.writer, &rig.admin(), id)
        .await
        .unwrap();
    assert_eq!(
        read_document(rig.pool(), DocumentTarget::Factory)
            .await
            .unwrap(),
        "## Build\n- f\n"
    );
}
