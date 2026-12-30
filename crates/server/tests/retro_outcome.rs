#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::retro::schema::{Decision, RetroError, RetroState};
use bauherr_server::retro::apply::apply_retro;
use bauherr_server::retro::converse::{prepare_opening, send_message, start_retro};
use bauherr_server::retro::outcome::{build_outcome, decide_change, decide_ticket, edit_change};
use bauherr_server::retro::store::{load_retro, save_agreed};
use bauherr_server::retro::{Error, Who};
use bauherr_server::store::memory::{DocumentTarget, document_versions};
use retro_support::{Model, Rig};
use sqlx::PgPool;

fn sentence(error: &Error) -> &str {
    match error {
        Error::Retro(
            RetroError::Invalid(text)
            | RetroError::NotFound(text)
            | RetroError::Undecided(text)
            | RetroError::NotAllowedToChangeMemory(text),
        ) => text,
        other => panic!("not a retro refusal: {other}"),
    }
}

async fn agreed_retro(rig: &Rig) -> i64 {
    let who = rig.bauherr();
    let id = start_retro(&rig.state, &who, &rig.input()).await.unwrap();
    prepare_opening(&rig.state, &who, id).await.unwrap();
    send_message(&rig.state, &who, id, "ok").await.unwrap();
    save_agreed(rig.pool(), id, &["p1".to_owned(), "p2".to_owned()])
        .await
        .unwrap();
    id
}

fn product_target(rig: &Rig) -> DocumentTarget {
    DocumentTarget::Product {
        workspace: rig.workspace(),
        product: rig.world.product,
    }
}

#[sqlx::test]
async fn building_the_outcome_stores_it_and_moves_the_retro_to_outcome(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let outcome = build_outcome(rig.pool(), &rig.bauherr(), id).await.unwrap();
    let ids: Vec<_> = outcome
        .documents
        .iter()
        .map(|document| (document.scope.as_str(), document.changes.len()))
        .collect();
    assert_eq!(ids, [("factory", 0), ("workspace", 1), ("product", 1)]);
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (retro.state, retro.outcome),
        (RetroState::Outcome, Some(outcome))
    );
}

#[sqlx::test]
async fn building_again_keeps_what_the_owner_decided_and_edited_and_the_current_documents_are_the_base(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let who = rig.bauherr();
    build_outcome(rig.pool(), &who, id).await.unwrap();
    decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap();
    edit_change(rig.pool(), &who, id, "p1", "  - Own words.  ")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO memory_document_versions (workspace_id, product_id, scope, body, author, reason)
         VALUES ($1, $2, 'product', 'newer', 'x', 'edited')",
    )
    .bind(rig.workspace())
    .bind(rig.world.product)
    .execute(rig.pool())
    .await
    .unwrap();
    let again = build_outcome(rig.pool(), &who, id).await.unwrap();
    let product = &again.documents[2];
    assert_eq!(product.base, "newer");
    assert_eq!(
        (product.changes[0].decision, product.changes[0].add.as_str()),
        (Decision::Keep, "- Own words.")
    );
    assert_eq!(again.documents[1].changes[0].decision, Decision::Undecided);
}

#[sqlx::test]
async fn an_applied_retro_takes_no_more_building_deciding_or_editing(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let who = rig.bauherr();
    build_outcome(rig.pool(), &who, id).await.unwrap();
    for change in ["p1", "p2"] {
        decide_change(rig.pool(), &who, id, change, Decision::Discard)
            .await
            .unwrap();
    }
    apply_retro(&rig.state, &rig.writer, &who, id)
        .await
        .unwrap();
    let applied = "This Retro is already applied.";
    assert_eq!(
        sentence(&build_outcome(rig.pool(), &who, id).await.unwrap_err()),
        applied
    );
    let error = decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap_err();
    assert_eq!(sentence(&error), applied);
    assert_eq!(
        sentence(
            &edit_change(rig.pool(), &who, id, "p1", "x")
                .await
                .unwrap_err()
        ),
        applied
    );
    assert_eq!(
        sentence(
            &decide_ticket(rig.pool(), &who, id, "t", Decision::Keep)
                .await
                .unwrap_err()
        ),
        applied
    );
}

#[sqlx::test]
async fn deciding_needs_an_outcome_and_an_edit_needs_text(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let who = rig.bauherr();
    let error = decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap_err();
    assert_eq!(sentence(&error), "This Retro has no outcome yet.");
    build_outcome(rig.pool(), &who, id).await.unwrap();
    let error = edit_change(rig.pool(), &who, id, "p1", "  \n")
        .await
        .unwrap_err();
    assert_eq!(
        sentence(&error),
        "A change cannot be empty: discard it instead."
    );
    let kept = decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap();
    assert_eq!(kept.documents[2].changes[0].decision, Decision::Keep);
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.state, RetroState::Outcome);
}

#[sqlx::test]
async fn an_applied_retro_answers_its_outcome_to_anyone_of_the_workspace_without_a_check(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let who = rig.bauherr();
    build_outcome(rig.pool(), &who, id).await.unwrap();
    for change in ["p1", "p2"] {
        decide_change(rig.pool(), &who, id, change, Decision::Discard)
            .await
            .unwrap();
    }
    let done = apply_retro(&rig.state, &rig.writer, &who, id)
        .await
        .unwrap();
    let owner = rig.who("product-owner");
    assert_eq!(
        apply_retro(&rig.state, &rig.writer, &owner, id)
            .await
            .unwrap(),
        done
    );
}

#[sqlx::test]
async fn apply_needs_an_outcome_and_a_retro_of_the_workspace(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert_eq!(sentence(&error), "This Retro has no outcome yet.");
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id + 100)
        .await
        .unwrap_err();
    assert_eq!(sentence(&error), "This Retro has no outcome yet.");
    build_outcome(rig.pool(), &rig.bauherr(), id).await.unwrap();
    let elsewhere = Who {
        person: rig.person("bauherr"),
        workspace: rig.workspace() + 100,
    };
    assert!(
        apply_retro(&rig.state, &rig.writer, &elsewhere, id)
            .await
            .is_err()
    );
}

#[sqlx::test]
async fn an_apply_that_stopped_after_a_document_goes_on_without_saving_it_twice(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = agreed_retro(&rig).await;
    let who = rig.bauherr();
    build_outcome(rig.pool(), &who, id).await.unwrap();
    decide_change(rig.pool(), &who, id, "p1", Decision::Keep)
        .await
        .unwrap();
    decide_change(rig.pool(), &who, id, "p2", Decision::Discard)
        .await
        .unwrap();
    apply_retro(&rig.state, &rig.writer, &who, id)
        .await
        .unwrap();
    sqlx::query("UPDATE retros SET state = 'outcome' WHERE id = $1")
        .bind(id)
        .execute(rig.pool())
        .await
        .unwrap();
    apply_retro(&rig.state, &rig.writer, &who, id)
        .await
        .unwrap();
    assert_eq!(
        document_versions(rig.pool(), product_target(&rig))
            .await
            .unwrap()
            .len(),
        1
    );
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.state, RetroState::Applied);
}
