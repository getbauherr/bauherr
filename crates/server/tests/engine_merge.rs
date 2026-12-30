#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;

use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeRead, ForgeWrite, NewPullRequest, PullState};
use bauherr_server::engine::{SubmitResult, Unwired};
use common::REPO;
use engine_support::{BUILDER, Pull, Rig, Wiring, brief, build, intake};
use sqlx::PgPool;
use writer_support::{failing, github, pull_request};

async fn merging(pool: PgPool) -> Rig {
    Rig::with(pool, Wiring::Merging, Arc::new(Unwired)).await
}

fn refuse_once(rig: &Rig, detail: &str) {
    let refused = github("PUT", 405, detail);
    let once = failing(Op::MergePullRequest, refused, Some(1));
    rig.bench.app.forge.fail(once);
}

fn merge_calls(rig: &Rig) -> usize {
    let calls = rig.bench.app.forge.calls();
    let merges = calls.iter().filter(|call| call.op == Op::MergePullRequest);
    merges.count()
}

async fn state_of(rig: &Rig, number: i64) -> PullState {
    let pull = rig.bench.app.forge.get_pull_request(REPO, number).await;
    pull.unwrap().state
}

#[sqlx::test]
async fn a_verified_pull_request_is_merged_on_the_forge(pool: PgPool) {
    let rig = merging(pool).await;
    let (id, pull) = rig.to_verify().await;
    rig.verdict(id, &pull, "p1", true).await;

    assert_eq!(state_of(&rig, pull.number).await, PullState::Merged);
    let view = rig.view(id).await;
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
}

#[sqlx::test]
async fn a_branch_that_is_behind_is_brought_up_to_date_and_merged_without_a_question(pool: PgPool) {
    let rig = merging(pool).await;
    let (id, pull) = rig.to_verify().await;
    let forge = &rig.bench.app.forge;
    forge.commit(REPO, "main", "b.txt", "y").unwrap();
    refuse_once(
        &rig,
        "Head branch is out of date. Review and try the merge again.",
    );
    rig.verdict(id, &pull, "p1", true).await;

    let view = rig.view(id).await;
    assert_eq!(view.count("pull.updated"), 1);
    assert_eq!(view.count("run.failed") + view.count("question.asked"), 0);
    assert_eq!(state_of(&rig, pull.number).await, PullState::Merged);
}

#[sqlx::test]
async fn a_merge_conflict_sends_the_ticket_back_to_build(pool: PgPool) {
    let rig = merging(pool).await;
    let (id, pull) = rig.to_verify().await;
    let forge = &rig.bench.app.forge;
    forge.commit(REPO, "main", "a.txt", "other").unwrap();
    refuse_once(&rig, "Pull Request is not mergeable");
    rig.verdict(id, &pull, "p1", true).await;

    let view = rig.view(id).await;
    assert_eq!(view.count("pull.conflicted"), 1);
    assert_eq!(view.count("question.asked"), 0);
    assert_eq!((view.stage, view.waiting_on), ("build", "agents"));
}

#[sqlx::test]
async fn a_refusal_the_factory_cannot_mend_asks_once_and_merges_on_check_again(pool: PgPool) {
    let rig = merging(pool).await;
    let (id, pull) = rig.to_verify().await;
    refuse_once(
        &rig,
        "At least 1 approving review is required by reviewers with write access.",
    );
    rig.verdict(id, &pull, "p1", true).await;

    let view = rig.view(id).await;
    assert_eq!(view.at().2.as_deref(), Some("question:failed-runs"));
    assert_eq!(view.options(), ["check-again", "discard"]);
    assert_eq!(merge_calls(&rig), 1);

    rig.answer(id, "question:failed-runs", "check-again")
        .await
        .unwrap();
    assert_eq!(merge_calls(&rig), 2);
    assert_eq!(state_of(&rig, pull.number).await, PullState::Merged);
}

#[sqlx::test]
async fn a_ticket_built_on_another_branch_waits_for_its_base_then_merges_on_main(pool: PgPool) {
    let rig = merging(pool).await;
    let child = rig.fresh().await;
    let base = rig.fresh().await;
    for id in [child, base] {
        rig.accepted(id, BUILDER, &intake()).await;
    }
    for id in [child, base] {
        rig.accepted(id, BUILDER, &brief(false)).await;
    }
    let forge = &rig.bench.app.forge;
    forge.create_branch(REPO, "base", None).unwrap();
    let base_sha = forge.commit(REPO, "base", "a.txt", "a").unwrap();
    let opened = forge.open_pull_request(REPO, pull_request("base", "", "base"));
    let base_pull = Pull {
        number: opened.await.unwrap().number,
        sha: base_sha,
    };
    forge.create_branch(REPO, "child", Some("base")).unwrap();
    let child_sha = forge.commit(REPO, "child", "b.txt", "b").unwrap();
    let stacked = NewPullRequest {
        base: "base".to_owned(),
        ..pull_request("child", "", "child")
    };
    let child_pull = Pull {
        number: forge.open_pull_request(REPO, stacked).await.unwrap().number,
        sha: child_sha,
    };
    rig.mirror().await;
    rig.accepted(child, BUILDER, &build(&child_pull, "p1"))
        .await;
    rig.accepted(base, BUILDER, &build(&base_pull, "p1")).await;

    let taken = rig.verdict(child, &child_pull, "p1", true).await;
    assert_eq!(taken, SubmitResult::Accepted);
    let waiting = rig.view(child).await;
    assert_eq!((waiting.stage, waiting.waiting_on), ("ship", "nobody"));
    assert_eq!(
        waiting.parked.as_deref(),
        Some("Waiting for #2 to merge first"),
        "the base is named by its ticket"
    );
    assert_eq!(state_of(&rig, child_pull.number).await, PullState::Open);

    rig.verdict(base, &base_pull, "p1", true).await;
    assert_eq!(state_of(&rig, base_pull.number).await, PullState::Merged);
    let merged = forge.get_pull_request(REPO, child_pull.number).await;
    let merged = merged.unwrap();
    assert_eq!(
        (merged.state, merged.base.as_str()),
        (PullState::Merged, "main")
    );
    let view = rig.view(child).await;
    assert_eq!(view.count("ship.merged"), 1);
    assert_eq!(view.parked, None);
}
