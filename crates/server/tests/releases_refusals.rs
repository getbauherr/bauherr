#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use bauherr_core::releases::run_steps::{RunOption, RunState};
use bauherr_forge::DeploymentState;
use bauherr_server::forge_io::writer::WriteError;
use bauherr_server::releases::run_store::{NewRun, create_run};
use bauherr_server::releases::{ProductAt, ReleaseError};
use releases_support::{Rig, VERSION};
use sqlx::PgPool;

#[sqlx::test]
async fn nothing_is_released_before_the_repository_was_read(pool: PgPool) {
    let rig = Rig::new(pool).await;
    assert_eq!(
        rig.refusal(VERSION).await,
        "The repository has not been read yet."
    );
}

#[sqlx::test]
async fn a_version_that_is_taken_or_malformed_is_refused(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    for version in ["v0.6.0", "0.6.0", "next", "v0.7.0-rc.1"] {
        let sentence =
            format!("{version} is already used or is not a version number such as v1.2.3.");
        assert_eq!(rig.refusal(version).await, sentence);
    }
    rig.assert_nothing_written().await;
}

#[sqlx::test]
async fn a_release_needs_a_build_on_staging_and_a_product_the_factory_releases(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    sqlx::query(
        "UPDATE ticket_sources SET release_state = jsonb_set(release_state, '{staging}', 'null')",
    )
    .execute(&rig.app.pool)
    .await
    .unwrap();
    assert_eq!(
        rig.refusal(VERSION).await,
        "Staging reports no deployment, so there is no build to release."
    );
    sqlx::query("UPDATE products SET release_mode = 'direct'")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    assert_eq!(
        rig.refusal(VERSION).await,
        "This product releases without the factory."
    );
    rig.assert_nothing_written().await;
}

#[sqlx::test]
async fn a_product_with_release_gaps_is_not_released(pool: PgPool) {
    let rig = Rig::setup(pool, false, true).await;
    let sentence = "The repository has release gaps. Fix them in the product settings first.";
    assert_eq!(rig.refusal(VERSION).await, sentence);
    rig.assert_nothing_written().await;
    assert_eq!(rig.panel().await.refusal.as_deref(), Some(sentence));
}

#[sqlx::test]
async fn nothing_is_released_when_nothing_was_merged_since_the_last_version(pool: PgPool) {
    let rig = Rig::setup(pool, true, false).await;
    assert_eq!(
        rig.refusal(VERSION).await,
        "Nothing was merged since the last version."
    );
    rig.assert_nothing_written().await;
}

#[sqlx::test]
async fn a_second_release_of_the_product_waits_for_the_open_one(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    assert_eq!(
        rig.refusal("v0.7.1").await,
        "Releasing v0.7.0 is not finished yet."
    );
    let second = NewRun {
        at: rig.at(),
        version: "v0.7.1",
        sha: &first.sha,
        body: "",
        tickets: &[],
    };
    let refused = create_run(&rig.app.pool, &second).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Another release of this product is not finished yet."
    );
    let versions: Vec<String> = sqlx::query_scalar("SELECT version FROM product_releases")
        .fetch_all(&rig.app.pool)
        .await
        .unwrap();
    assert_eq!(versions, [VERSION]);
}

#[sqlx::test]
async fn another_workspace_or_product_cannot_answer_a_stopped_release(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Failure);
    rig.advance(first.id).await;
    let ProductAt { workspace, product } = rig.at();
    let elsewhere = [
        ProductAt {
            workspace: workspace + 999,
            product,
        },
        ProductAt {
            workspace,
            product: product + 999,
        },
    ];
    for at in elsewhere {
        rig.releaser
            .answer(at, first.id, RunOption::ReleaseFixedLater)
            .await
            .unwrap();
    }
    assert_eq!(rig.advance(first.id).await.state, RunState::Failed);
    rig.releaser
        .answer(rig.at(), first.id, RunOption::ReleaseFixedLater)
        .await
        .unwrap();
    assert_eq!(rig.advance(first.id).await.state, RunState::Abandoned);
}

#[sqlx::test]
async fn a_product_that_only_observes_leaves_the_run_as_it_is(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    sqlx::query("UPDATE products SET state = 'observing'")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    let error = rig.try_start(VERSION).await.unwrap_err();
    assert!(
        matches!(error, ReleaseError::Write(WriteError::ProductObserving(_))),
        "{error:?}"
    );
    let (state, claimed, steps): (String, bool, String) = sqlx::query_as(
        "SELECT state, claimed_at IS NOT NULL, steps->0->>'status' FROM product_releases",
    )
    .fetch_one(&rig.app.pool)
    .await
    .unwrap();
    assert_eq!(
        (state.as_str(), claimed, steps.as_str()),
        ("running", false, "todo")
    );
    rig.assert_nothing_written().await;
}
