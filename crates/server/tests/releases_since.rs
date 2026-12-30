#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use bauherr_core::releases::edits::ItemEdit;
use bauherr_core::releases::notes::Kind;
use bauherr_core::releases::run_steps::{ReleaseRun, RunOption, RunState};
use bauherr_core::releases::version::Bump;
use bauherr_forge::DeploymentState;
use bauherr_forge::fake::Op;
use bauherr_server::releases::{
    NotesAt, Proposal, UNRELEASED, edit_item, read_notes, write_notes_for,
};
use common::{REPO, at};
use releases_support::{Merge, Rig, VERSION, states};
use sqlx::PgPool;

const LATER: &str = "2026-11-24T09:00:00Z";

fn third() -> Merge<'static> {
    Merge {
        merged_at: LATER,
        ..Merge::visible("Plans as pictures", 3)
    }
}

async fn given_up(rig: &Rig) {
    let first = rig.start().await;
    rig.deployed(DeploymentState::Failure);
    rig.advance(first.id).await;
    let later = RunOption::ReleaseFixedLater;
    rig.releaser
        .answer(rig.at(), first.id, later)
        .await
        .unwrap();
}

#[sqlx::test]
async fn everything_since_the_last_real_release_counts_and_candidates_are_ignored(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let candidate = rig.forge().commit(REPO, "main", "rc.txt", "rc").unwrap();
    let made = at("2026-11-23T10:00:00Z");
    rig.forge().set_commit_date(REPO, &candidate, made);
    rig.forge()
        .add_release(REPO, "v0.7.0-rc.1", &candidate, "", Some(made));
    rig.merge(third()).await;
    rig.refresh().await;
    let panel = rig.panel().await;
    assert_eq!((panel.since.as_deref(), panel.changes), (Some("v0.6.0"), 3));
    assert_eq!(panel.proposal.version.as_deref(), Some(VERSION));
    assert_eq!(
        rig.page().await.ready.unwrap().since.as_deref(),
        Some("v0.6.0")
    );
    let run = rig.start().await;
    assert_eq!(run.tickets.len(), 3);
    assert!(run.body.contains("Plans as pictures"));
    assert!(run.body.contains("Memory as documents"));
}

#[sqlx::test]
async fn the_notes_are_written_at_the_press_and_keep_what_the_owner_wrote(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let pool = &rig.app.pool;
    let notes = NotesAt {
        workspace: rig.world.workspace,
        product: rig.world.product,
        version: UNRELEASED,
    };
    let before = rig.releaser.ready(rig.at()).await.unwrap().unwrap().merged;
    write_notes_for(pool, rig.app.llm.as_ref(), &notes, &before)
        .await
        .unwrap();
    let stored = read_notes(pool, notes.product, UNRELEASED)
        .await
        .unwrap()
        .unwrap();
    let first = stored
        .items
        .iter()
        .find(|item| item.kind == Kind::New)
        .unwrap();
    let edit = ItemEdit {
        title: "Owner wording".to_owned(),
        text: "The owner wrote this.".to_owned(),
        area: "Memory".to_owned(),
    };
    edit_item(pool, &notes, &first.id, &edit).await.unwrap();
    rig.merge(third()).await;
    rig.refresh().await;
    let run = rig.start().await;
    assert!(run.body.contains("The owner wrote this."));
    assert!(run.body.contains("Plans as pictures"));
    let released = read_notes(pool, notes.product, VERSION)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(released.items.len(), 3);
    rig.deployed(DeploymentState::Success);
    rig.advance(run.id).await;
    assert_eq!(
        read_notes(pool, notes.product, UNRELEASED).await.unwrap(),
        None
    );
}

#[sqlx::test]
async fn a_version_that_was_given_up_stays_used_and_the_next_free_one_is_proposed(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    given_up(&rig).await;
    let panel = rig.panel().await;
    assert_eq!(panel.refusal, None);
    assert_eq!(panel.proposal.version.as_deref(), Some("v0.7.1"));
    assert!(rig.refusal(VERSION).await.contains("already used"));
    assert_eq!(rig.try_start("v0.7.1").await.unwrap().version, "v0.7.1");
}

#[sqlx::test]
async fn the_release_control_is_read_from_stored_state_without_a_forge_call(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let before = rig.forge().calls().len();
    rig.releaser.ready(rig.at()).await.unwrap();
    rig.panel().await;
    rig.page().await;
    assert_eq!(rig.forge().calls().len(), before);
}

#[sqlx::test]
async fn a_release_that_was_given_up_does_not_count_as_the_last_release(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    given_up(&rig).await;
    rig.refresh().await;
    let panel = rig.panel().await;
    assert_eq!((panel.since.as_deref(), panel.changes), (Some("v0.6.0"), 2));
    assert_eq!(panel.refusal, None);
    assert_eq!(panel.proposal.version.as_deref(), Some("v0.7.1"));
}

#[sqlx::test]
async fn a_fix_proposes_a_patch_and_only_a_breaking_signal_a_major(pool: PgPool) {
    let rig = Rig::setup(pool, true, false).await;
    let fix = Merge {
        tag: "behaviour",
        bug: true,
        ..Merge::visible("Sign-in works again", 1)
    };
    rig.merge(fix).await;
    rig.refresh().await;
    let patch = Proposal {
        version: Some("v0.6.1".to_owned()),
        bump: Bump::Patch,
    };
    assert_eq!(rig.panel().await.proposal, patch);
    let breaking = Merge {
        merged_at: "2026-11-22T11:00:00Z",
        labels: &["Breaking"],
        ..Merge::visible("Drop the old export", 2)
    };
    rig.merge(breaking).await;
    rig.refresh().await;
    let major = Proposal {
        version: Some(VERSION.to_owned()),
        bump: Bump::Major,
    };
    assert_eq!(rig.panel().await.proposal, major);
}

#[sqlx::test]
async fn a_pull_request_title_with_the_breaking_mark_is_breaking(pool: PgPool) {
    let rig = Rig::setup(pool, true, false).await;
    rig.merge(Merge::visible("feat(core)!: Drop the old export", 1))
        .await;
    rig.refresh().await;
    assert_eq!(rig.panel().await.proposal.bump, Bump::Major);
}

async fn recover(rig: &Rig, run: &ReleaseRun) -> usize {
    let failed = run.state == RunState::Failed;
    if failed {
        let again = RunOption::CheckAgain;
        rig.releaser.answer(rig.at(), run.id, again).await.unwrap();
    }
    rig.start().await;
    rig.advance(run.id).await;
    usize::from(failed)
}

/// The forge refuses `op` once, at the start when `early` and after the deploy otherwise: the run stops
/// there, and running everything again finishes it with one tag, release, deploy and comment per Ticket.
async fn stops_after(pool: PgPool, op: Option<Op>, early: bool) {
    let rig = Rig::setup(pool, true, true).await;
    if let (Some(op), true) = (op, early) {
        rig.fail_once(op);
    }
    let first = rig.start().await;
    let mut stops = recover(&rig, &first).await;
    rig.deployed(DeploymentState::Success);
    if let (Some(op), false) = (op, early) {
        rig.fail_once(op);
    }
    stops += recover(&rig, &rig.advance(first.id).await).await;
    assert_eq!(rig.advance(first.id).await.state, RunState::Done);
    assert_eq!(stops, usize::from(op.is_some()));
    rig.assert_written_once().await;
}

macro_rules! stops_after {
    ($($name:ident: $op:expr, $early:expr;)*) => {$(
        #[sqlx::test]
        async fn $name(pool: PgPool) {
            stops_after(pool, $op, $early).await;
        }
    )*};
}

stops_after! {
    a_run_stopped_at_the_tag_step_resumes: Some(Op::DraftRelease), true;
    a_run_stopped_at_the_deploy_step_resumes: Some(Op::GetRepository), true;
    a_run_that_never_stopped_writes_once: None, false;
    a_run_stopped_at_the_check_step_resumes: Some(Op::CommitEndpoint), false;
    a_run_stopped_at_the_publish_step_resumes: Some(Op::PublishRelease), false;
    a_run_stopped_at_the_tell_step_resumes: Some(Op::CommentOnIssue), false;
}

async fn published_then_stopped(rig: &Rig) -> i64 {
    rig.fail_once(Op::CommentOnIssue);
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    let stopped = states(&rig.advance(first.id).await);
    assert_eq!(stopped[4..], ["publish:done", "tell:failed"]);
    first.id
}

#[sqlx::test]
async fn after_the_notes_are_published_only_checking_again_is_offered(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let id = published_then_stopped(&rig).await;
    let question = rig.panel().await.run.unwrap().question.unwrap();
    assert_eq!(question.options, [RunOption::CheckAgain]);
    let later = RunOption::ReleaseFixedLater;
    rig.releaser.answer(rig.at(), id, later).await.unwrap();
    assert_eq!(rig.panel().await.run.unwrap().state, RunState::Failed);
}

#[sqlx::test]
async fn a_published_release_is_the_last_one_and_checking_again_tells_the_tickets(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let id = published_then_stopped(&rig).await;
    rig.refresh().await;
    assert_eq!(rig.panel().await.since.as_deref(), Some(VERSION));
    let again = RunOption::CheckAgain;
    rig.releaser.answer(rig.at(), id, again).await.unwrap();
    rig.refresh().await;
    let after = rig.panel().await;
    assert_eq!(
        (after.run, after.since.as_deref(), after.changes),
        (None, Some(VERSION), 0)
    );
    for issue in &rig.issues {
        assert_eq!(rig.told(*issue).await, 1);
    }
}
