#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::retro::schema::{Decision, RetroState};
use bauherr_forge::fake::{Failure, Op};
use bauherr_forge::{ForgeError, ForgeKind};
use bauherr_server::retro::apply::apply_retro;
use bauherr_server::retro::converse::{prepare_opening, start_retro};
use bauherr_server::retro::outcome::{build_outcome, decide_ticket};
use bauherr_server::retro::store::load_retro;
use retro_support::{FACTORY_REPO, Model, Rig};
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

fn ticket_proposal(id: &str, title: &str, repo: &str) -> serde_json::Value {
    json!({
        "id": id, "level": "ticket", "title": title, "cause": "", "evidence": [], "confidence": "high",
        "ticket": { "title": title, "body": "Why it matters.", "repo": repo }
    })
}

async fn with_tickets(rig: &Rig) -> i64 {
    let id = begin(rig).await;
    sqlx::query("UPDATE retros SET agreed = '[\"t1\",\"t2\"]'::jsonb WHERE id = $1")
        .bind(id)
        .execute(rig.pool())
        .await
        .unwrap();
    let proposals = [
        ticket_proposal("t1", "Check secrets first", "factory"),
        ticket_proposal("t2", "Fit the sentence at 375 px", "product"),
    ];
    sqlx::query(
        "INSERT INTO retro_messages (workspace_id, retro_id, role, body, parts)
         VALUES ($1, $2, 'assistant', 'More', $3)",
    )
    .bind(rig.workspace())
    .bind(id)
    .bind(json!({ "proposals": proposals, "raw": "{}" }))
    .execute(rig.pool())
    .await
    .unwrap();
    build_outcome(rig.pool(), &rig.bauherr(), id).await.unwrap();
    id
}

#[sqlx::test]
async fn opens_each_kept_ticket_once_on_its_repository_also_when_apply_is_pressed_again_after_an_error(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = with_tickets(&rig).await;
    for ticket in ["t1", "t2"] {
        decide_ticket(rig.pool(), &rig.bauherr(), id, ticket, Decision::Keep)
            .await
            .unwrap();
    }
    let (product_before, factory_before) = (rig.issues("acme/app"), rig.issues(FACTORY_REPO));
    rig.app.forge.fail(Failure {
        op: Op::CreateIssue,
        error: ForgeError::from_status(
            ForgeKind::Github,
            "POST",
            "/repos/acme/app/issues",
            422,
            "forge down",
        ),
        repo: Some("acme/app".to_owned()),
        number: None,
        times: Some(1),
        after_effect: false,
    });
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("forge down"), "{error}");
    assert_eq!(rig.issues(FACTORY_REPO), factory_before + 1);
    for _ in 0..2 {
        apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
            .await
            .unwrap();
    }
    assert_eq!(rig.issues(FACTORY_REPO), factory_before + 1);
    assert_eq!(rig.issues("acme/app"), product_before + 1);
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retro.state, RetroState::Applied);
    let numbers: Vec<_> = retro
        .outcome
        .unwrap()
        .tickets
        .iter()
        .map(|t| t.number.is_some())
        .collect();
    assert_eq!(numbers, [true, true]);
    let body = &rig.app.forge.issues("acme/app")[0].body;
    let day = retro.at.format("%Y-%m-%d");
    assert!(
        body.contains(&format!("Why it matters.\n\nFrom the Retro of {day}.")),
        "{body}"
    );
    assert!(body.contains(&format!("bauherr-retro-{id}-t2")), "{body}");
}

#[sqlx::test]
async fn opens_nothing_for_a_dropped_ticket(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = with_tickets(&rig).await;
    for ticket in ["t1", "t2"] {
        decide_ticket(rig.pool(), &rig.bauherr(), id, ticket, Decision::Discard)
            .await
            .unwrap();
    }
    let before = rig.issues("acme/app");
    apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap();
    assert_eq!(rig.issues("acme/app"), before);
    assert_eq!(rig.issues(FACTORY_REPO), 0);
}

#[sqlx::test]
async fn a_factory_ticket_needs_the_factory_repository_connected_as_a_product(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = with_tickets(&rig).await;
    decide_ticket(rig.pool(), &rig.bauherr(), id, "t1", Decision::Keep)
        .await
        .unwrap();
    decide_ticket(rig.pool(), &rig.bauherr(), id, "t2", Decision::Discard)
        .await
        .unwrap();
    sqlx::query("DELETE FROM ticket_sources WHERE product_id = $1")
        .bind(rig.factory_product)
        .execute(rig.pool())
        .await
        .unwrap();
    let error = apply_retro(&rig.state, &rig.writer, &rig.bauherr(), id)
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Connect acme/factory as a Product first: factory tickets open there."
    );
}
