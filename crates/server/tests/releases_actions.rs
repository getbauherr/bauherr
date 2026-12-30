#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use axum::http::StatusCode;
use bauherr_forge::DeploymentState;
use bauherr_server::error::ApiError;
use bauherr_server::releases::actions::{
    NoteAddRequest, NoteEditRequest, NoteRef, ReleaseAnswerRequest, ReleaseStartRequest,
};
use bauherr_server::releases::panel::StepShown;
use bauherr_server::releases::{
    ActionResult, ProductAt, add_note, answer_release, edit_note, releases_page_view, remove_note,
    start_release, write_notes,
};
use releases_support::{Rig, VERSION};
use sqlx::PgPool;

const PUBLIC: &str = "https://bauherr.test";

fn not_found<T>(answer: &Result<T, ApiError>) -> bool {
    matches!(answer, Err(ApiError::NotFound))
}

fn start_of(version: &str) -> ReleaseStartRequest {
    ReleaseStartRequest {
        version: version.to_owned(),
    }
}

fn answer_of(run: &str, option: &str) -> ReleaseAnswerRequest {
    ReleaseAnswerRequest {
        run: run.to_owned(),
        option: option.to_owned(),
    }
}

fn edit_of(item: &str) -> NoteEditRequest {
    NoteEditRequest {
        item: item.to_owned(),
        title: "Memory documents".to_owned(),
        text: "You own the memory.".to_owned(),
        area: "Memory".to_owned(),
    }
}

fn add_of(kind: &str) -> NoteAddRequest {
    NoteAddRequest {
        kind: kind.to_owned(),
        title: String::new(),
        text: "Search finds archived tickets again.".to_owned(),
        area: "Tickets".to_owned(),
    }
}

#[sqlx::test]
async fn the_page_and_every_write_answer_only_for_a_product_of_the_workspace(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let releaser = &rig.releaser;
    let ProductAt { workspace, product } = rig.at();
    let page = releases_page_view(releaser, workspace, None).await.unwrap();
    assert_eq!(page.view.product.map(|shown| shown.id), Some(product));
    assert_eq!(page.panel.unwrap().changes, 2);
    let stranger = releases_page_view(releaser, workspace + 999, Some(product))
        .await
        .unwrap();
    assert_eq!((stranger.view.products.len(), stranger.panel), (0, None));

    let foreign = ProductAt {
        workspace: workspace + 999,
        product,
    };
    let item = NoteRef {
        item: "none".to_owned(),
    };
    assert!(not_found(&write_notes(releaser, foreign).await));
    assert!(not_found(
        &edit_note(releaser, foreign, edit_of("none")).await
    ));
    assert!(not_found(
        &add_note(releaser, foreign, add_of("fixed")).await
    ));
    assert!(not_found(&remove_note(releaser, foreign, &item).await));
    assert!(not_found(
        &start_release(releaser, foreign, &start_of(VERSION), PUBLIC).await
    ));
    assert!(not_found(
        &answer_release(releaser, foreign, &answer_of("1", "check-again")).await
    ));
    rig.assert_nothing_written().await;
    assert_eq!(rig.page().await.notes, None);
}

#[sqlx::test]
async fn the_owner_writes_edits_adds_and_removes_notes_from_the_page(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let (releaser, here, done) = (&rig.releaser, rig.at(), ActionResult::default());
    assert_eq!(write_notes(releaser, here).await.unwrap(), done);
    let written = rig.page().await.notes.unwrap().items;
    assert_eq!(written.len(), 2);
    assert_eq!(
        edit_note(releaser, here, edit_of(&written[0].id))
            .await
            .unwrap(),
        done
    );
    assert_eq!(
        add_note(releaser, here, add_of("other")).await.unwrap(),
        done
    );
    assert_eq!(
        add_note(releaser, here, add_of("fixed")).await.unwrap(),
        done
    );
    let second = NoteRef {
        item: written[1].id.clone(),
    };
    assert_eq!(remove_note(releaser, here, &second).await.unwrap(), done);
    let after = rig.page().await.notes.unwrap().items;
    let marks: Vec<(&str, bool, bool, bool)> = after
        .iter()
        .map(|item| (item.text.as_str(), item.edited, item.added, item.removed))
        .collect();
    let expected = [
        ("You own the memory.", true, false, false),
        ("Memory as documents works.", false, false, true),
        ("Search finds archived tickets again.", false, true, false),
    ];
    assert_eq!(marks, expected);
}

#[sqlx::test]
async fn a_start_from_the_page_answers_its_refusal_and_an_answer_that_reads_wrong_does_nothing(
    pool: PgPool,
) {
    let rig = Rig::setup(pool, true, true).await;
    let (releaser, here, done) = (&rig.releaser, rig.at(), ActionResult::default());
    let refused = start_release(releaser, here, &start_of("v0.6.0"), PUBLIC)
        .await
        .unwrap();
    let sentence = "v0.6.0 is already used or is not a version number such as v1.2.3.";
    assert_eq!(refused.error.as_deref(), Some(sentence));
    let started = start_release(releaser, here, &start_of(" v0.7.0 "), PUBLIC)
        .await
        .unwrap();
    assert_eq!(started, done);
    let body: String = sqlx::query_scalar("SELECT body FROM product_releases")
        .fetch_one(&rig.app.pool)
        .await
        .unwrap();
    assert!(body.contains(&format!("{PUBLIC}/releases?product={}#notes", here.product)));
    let run = rig.panel().await.run.unwrap();
    let shown: Vec<StepShown> = run.steps.iter().map(|step| step.status).collect();
    let (did, todo) = (StepShown::Done, StepShown::Todo);
    assert_eq!(shown, [did, did, StepShown::Doing, todo, todo, todo]);

    rig.deployed(DeploymentState::Failure);
    rig.advance(run.id).await;
    let id = run.id.to_string();
    for (run, option) in [
        ("x", "check-again"),
        ("0", "check-again"),
        (id.as_str(), "give-up"),
    ] {
        let answer = answer_release(releaser, here, &answer_of(run, option)).await;
        assert_eq!(answer.unwrap(), done);
    }
    assert!(rig.panel().await.run.unwrap().question.is_some());
    let later = answer_of(&format!(" {id} "), "release-fixed-later");
    assert_eq!(answer_release(releaser, here, &later).await.unwrap(), done);
    assert_eq!(rig.panel().await.run, None);
}

#[sqlx::test]
async fn a_start_the_forge_writer_refuses_answers_bad_gateway(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    sqlx::query("UPDATE products SET state = 'observing'")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    let answer = start_release(&rig.releaser, rig.at(), &start_of(VERSION), PUBLIC).await;
    assert!(matches!(
        answer,
        Err(ApiError::Refused(StatusCode::BAD_GATEWAY, _))
    ));
}

#[sqlx::test]
async fn the_page_of_a_stopped_release_is_served_in_this_shape(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Failure);
    rig.advance(first.id).await;
    let ProductAt { workspace, product } = rig.at();
    let mut page = releases_page_view(&rig.releaser, workspace, Some(product))
        .await
        .unwrap();
    let notes = page.view.notes.as_mut().unwrap();
    notes.generated_at = "(now)".to_owned();
    for (index, item) in notes.items.iter_mut().enumerate() {
        item.id = format!("item-{index}");
    }
    insta::assert_snapshot!(serde_json::to_string_pretty(&page).unwrap());
}
