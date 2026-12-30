#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use std::collections::BTreeMap;

use bauherr_core::releases::run_steps::{RunOption, RunState, StepId, StepStatus};
use bauherr_core::releases::version::Bump;
use bauherr_forge::fake::Op;
use bauherr_forge::{DeployStart, DeploymentState, ForgeRead};
use bauherr_server::releases::Proposal;
use bauherr_server::releases::run_store::{claim, read_run};
use chrono::TimeDelta;
use common::REPO;
use releases_support::{Rig, VERSION, states};
use sqlx::PgPool;

#[sqlx::test]
async fn the_next_version_is_proposed_and_nothing_is_refused_when_all_is_ready(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let panel = rig.panel().await;
    let proposal = Proposal {
        version: Some(VERSION.to_owned()),
        bump: Bump::Minor,
    };
    assert_eq!(panel.proposal, proposal);
    assert_eq!(panel.refusal, None);
    assert_eq!(panel.run, None);
    assert_eq!((panel.changes, panel.since.as_deref()), (2, Some("v0.6.0")));
    assert_eq!(panel.sha, rig.staging);
}

#[sqlx::test]
async fn a_release_tags_deploys_checks_publishes_and_tells_in_order_once(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    assert_eq!(
        states(&first),
        [
            "tag:done",
            "deploy:done",
            "wait:todo",
            "check:todo",
            "publish:todo",
            "tell:todo"
        ]
    );
    assert_eq!(
        rig.forge().release_by_tag(REPO, VERSION).await.unwrap(),
        None
    );
    assert!(rig.releases_of(VERSION)[0].draft);
    let deploy = DeployStart {
        workflow: ".github/workflows/production.yml".to_owned(),
        git_ref: VERSION.to_owned(),
        inputs: BTreeMap::from([("version".to_owned(), VERSION.to_owned())]),
    };
    assert_eq!(rig.forge().deploy_starts(REPO), [deploy]);
    assert!(first.steps[0].link.as_deref().unwrap().contains(VERSION));
    assert_eq!(
        first.steps[1].link.as_deref(),
        Some("https://fake/acme/app/actions")
    );

    rig.deployed(DeploymentState::Success);
    let done = rig.advance(first.id).await;
    assert_eq!(done.state, RunState::Done);
    assert!(
        done.steps
            .iter()
            .all(|step| step.status == StepStatus::Done)
    );
    assert_eq!(done.steps[5].detail.as_deref(), Some("2 tickets"));
    assert_eq!(
        done.steps[5].at.as_deref(),
        Some("2026-11-25T12:00:00.000Z")
    );
    let published = rig
        .forge()
        .release_by_tag(REPO, VERSION)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(published.sha, rig.staging);
    insta::assert_snapshot!(published.body);
    for issue in &rig.issues {
        assert_eq!(rig.told(*issue).await, 1);
    }
}

#[sqlx::test]
async fn running_again_after_any_step_writes_nothing_twice(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.start().await;
    rig.advance(first.id).await;
    rig.deployed(DeploymentState::Success);
    rig.advance(first.id).await;
    rig.start().await;
    rig.advance(first.id).await;
    rig.assert_written_once().await;
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM product_releases")
        .fetch_one(&rig.app.pool)
        .await
        .unwrap();
    assert_eq!(runs, 1);
}

#[sqlx::test]
async fn no_deploy_is_started_when_the_forge_already_shows_one(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    rig.deployed(DeploymentState::Pending);
    let run = rig.start().await;
    assert_eq!(states(&run)[1], "deploy:done");
    assert_eq!(rig.forge().deploy_starts(REPO), []);
}

#[sqlx::test]
async fn a_failing_production_deploy_stops_the_run_keeps_the_draft_and_asks(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Failure);
    let failed = rig.advance(first.id).await;
    assert_eq!(failed.state, RunState::Failed);
    assert_eq!(
        states(&failed),
        [
            "tag:done",
            "deploy:done",
            "wait:failed",
            "check:todo",
            "publish:todo",
            "tell:todo"
        ]
    );
    assert_eq!(
        failed.failure.as_deref(),
        Some("The production deploy failed.")
    );
    assert_eq!(
        rig.forge().release_by_tag(REPO, VERSION).await.unwrap(),
        None
    );
    let panel = rig.panel().await;
    let question = panel.run.unwrap().question.unwrap();
    assert_eq!(
        question.text,
        "Releasing v0.7.0 stopped: The production deploy failed."
    );
    assert_eq!(
        question.options,
        [RunOption::CheckAgain, RunOption::ReleaseFixedLater]
    );
    assert_eq!(
        panel.refusal.as_deref(),
        Some("Releasing v0.7.0 is not finished yet.")
    );

    rig.deployed(DeploymentState::Success);
    rig.releaser
        .answer(rig.at(), first.id, RunOption::CheckAgain)
        .await
        .unwrap();
    let published = rig
        .forge()
        .release_by_tag(REPO, VERSION)
        .await
        .unwrap()
        .unwrap();
    assert!(!published.draft);
    assert_eq!(rig.forge().deploy_starts(REPO).len(), 1);
    assert_eq!(rig.advance(first.id).await.state, RunState::Done);
}

#[sqlx::test]
async fn the_check_fails_when_production_shows_no_commit_and_the_owner_gives_the_version_up(
    pool: PgPool,
) {
    let rig = Rig::setup(pool, false, true).await;
    sqlx::query("UPDATE ticket_sources SET release_facts = jsonb_set(release_facts, '{commitEndpoint}', 'true')")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    let stopped = rig.advance(first.id).await;
    let failed = stopped
        .steps
        .iter()
        .find(|step| step.status == StepStatus::Failed)
        .unwrap();
    assert_eq!(failed.id, StepId::Check);
    let sentence = format!("Production does not show commit {}.", rig.staging);
    assert_eq!(failed.detail.as_deref(), Some(sentence.as_str()));
    assert_eq!(
        rig.forge().release_by_tag(REPO, VERSION).await.unwrap(),
        None
    );

    rig.releaser
        .answer(rig.at(), first.id, RunOption::ReleaseFixedLater)
        .await
        .unwrap();
    assert_eq!(rig.panel().await.run, None);
    assert!(rig.releases_of(VERSION)[0].draft);
}

#[sqlx::test]
async fn a_release_only_tags_drafts_starts_the_workflow_publishes_tells_and_reads(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let before = rig.forge().calls().len();
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    rig.advance(first.id).await;
    let allowed = [
        Op::DraftRelease,
        Op::StartDeploy,
        Op::PublishRelease,
        Op::LatestDeployment,
        Op::CommitEndpoint,
        Op::GetRepository,
        Op::ListIssueComments,
        Op::CommentOnIssue,
    ];
    let calls = rig.forge().calls();
    let other: Vec<Op> = calls[before..]
        .iter()
        .map(|call| call.op)
        .filter(|op| !allowed.contains(op))
        .collect();
    assert_eq!(other, []);
    assert!(
        calls[before..]
            .iter()
            .any(|call| call.op == Op::StartDeploy)
    );
}

#[sqlx::test]
async fn the_deploy_is_started_once_even_when_its_step_failed_after_the_start(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    rig.fail_once(Op::GetRepository);
    let first = rig.start().await;
    let failed = first
        .steps
        .iter()
        .find(|step| step.status == StepStatus::Failed)
        .unwrap();
    assert_eq!((failed.id, failed.started), (StepId::Deploy, Some(true)));
    assert_eq!(first.failure.as_deref(), Some("forge unavailable"));
    assert_eq!(rig.forge().deploy_starts(REPO).len(), 1);
    rig.releaser
        .answer(rig.at(), first.id, RunOption::CheckAgain)
        .await
        .unwrap();
    assert_eq!(rig.forge().deploy_starts(REPO).len(), 1);
    assert_eq!(states(&rig.advance(first.id).await)[1], "deploy:done");
}

#[sqlx::test]
async fn a_finished_release_counts_as_the_last_version_at_once(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    assert_eq!(rig.advance(first.id).await.state, RunState::Done);
    let panel = rig.panel().await;
    assert_eq!(
        panel.refusal.as_deref(),
        Some("Nothing was merged since the last version.")
    );
    assert_eq!(panel.proposal.version.as_deref(), Some("v0.7.1"));
    assert_eq!(
        rig.refusal("v0.7.1").await,
        "Nothing was merged since the last version."
    );
}

#[sqlx::test]
async fn production_that_never_reports_the_build_fails_the_run_after_thirty_minutes(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.app.clock.advance(TimeDelta::minutes(29));
    assert_eq!(rig.advance(first.id).await.state, RunState::Running);
    rig.app.clock.advance(TimeDelta::minutes(1));
    let failed = rig.advance(first.id).await;
    let sentence = format!(
        "Production did not report {} within 30 minutes.",
        rig.staging
    );
    assert_eq!(
        (failed.state, failed.failure),
        (RunState::Failed, Some(sentence))
    );
}

#[sqlx::test]
async fn a_run_another_worker_holds_is_left_alone_until_its_lease_ran_out(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    assert!(
        claim(&rig.app.pool, first.id, rig.app.state.clock.now())
            .await
            .unwrap()
    );
    assert_eq!(states(&rig.advance(first.id).await)[2], "wait:todo");
    rig.app.clock.advance(TimeDelta::minutes(2));
    assert_eq!(states(&rig.advance(first.id).await)[2], "wait:todo");
    rig.app.clock.advance(TimeDelta::seconds(1));
    assert_eq!(rig.advance(first.id).await.state, RunState::Done);
}

#[sqlx::test]
async fn the_schedule_advances_every_running_release_but_not_one_on_a_held_connection(
    pool: PgPool,
) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    rig.deployed(DeploymentState::Success);
    let hold = |until: &'static str| {
        let pool = rig.app.pool.clone();
        async move {
            sqlx::query("UPDATE connections SET forge_limits = $1")
                .bind(serde_json::json!({ "pausedUntil": until, "pauseReason": "rate-limit" }))
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    hold("2026-11-25T13:00:00.000Z").await;
    assert_eq!(rig.releaser.advance_running().await.unwrap(), 0);
    let waiting = read_run(&rig.app.pool, first.id).await.unwrap().unwrap();
    assert_eq!(states(&waiting)[2], "wait:todo");
    hold("2026-11-25T11:00:00.000Z").await;
    assert_eq!(rig.releaser.advance_running().await.unwrap(), 1);
    assert_eq!(rig.advance(first.id).await.state, RunState::Done);
    assert_eq!(rig.releaser.advance_running().await.unwrap(), 0);
}
