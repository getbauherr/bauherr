#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use bauherr_core::lifecycle::auto_accept::History;
use bauherr_core::state::Checks;
use bauherr_forge::{ForgeRead, ForgeWrite, NewIssue, NewPullRequest, PullState};
use bauherr_server::engine::{Check, Outside, Wired};
use bauherr_server::mirror::{LiveNeighbours, sync_sources};
use bauherr_server::state::MergeTarget;
use common::{NOW, REPO, TestApp, World, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{HOUR, Spec, ev, ev_with, happy_path, record, seed};

#[test]
fn the_live_outside_judges_checks_as_the_mirror_does() {
    let required = ["ci".to_owned()];
    let state = |status: &str, conclusion: Option<&str>| {
        let check = Check {
            name: "ci".to_owned(),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
        };
        Wired.checks_state(&[check], &required)
    };

    assert_eq!(Wired.checks_state(&[], &required), Checks::Pending);
    assert_eq!(state("in_progress", None), Checks::Pending);
    assert_eq!(state("completed", Some("success")), Checks::Passed);
    assert_eq!(state("completed", Some("failure")), Checks::Failed);
}

#[sqlx::test]
async fn the_live_outside_reads_mockups_and_send_backs_from_the_views(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut events = happy_path(3 * HOUR);
    events.push(ev_with(
        2 * HOUR,
        "result.sent-back",
        json!({ "note": "no" }),
    ));
    events.push(ev(HOUR, "result.accepted"));
    let spec = Spec::new(20, "done", "nobody").events(events);
    record(&app.pool, &world.alpha, spec).await;
    let mut conn = app.pool.acquire().await.unwrap();

    let screens = Wired.mockup_screens(&mut conn, world.tickets.brief_card);
    assert_eq!(screens.await.unwrap(), ["List"]);
    let (workspace, product) = (world.alpha.workspace, world.alpha.product);
    let history = Wired.send_back_history(&mut conn, workspace, product, at(NOW), 7);
    let counted = History {
        done: 2,
        sent_back: 1,
    };
    assert_eq!(history.await.unwrap(), counted);
    let other = Wired.send_back_history(&mut conn, workspace, world.other_product, at(NOW), 7);
    let none = History {
        done: 0,
        sent_back: 0,
    };
    assert_eq!(other.await.unwrap(), none);
}

#[sqlx::test]
async fn a_merging_app_merges_on_the_forge_through_the_writer(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let app = TestApp::merging(pool);
    let forge = &app.forge;
    let issue = NewIssue {
        title: "broken".to_owned(),
        body: String::new(),
        labels: Vec::new(),
    };
    forge.create_issue(REPO, issue).await.unwrap();
    forge.create_branch(REPO, "fix", None).unwrap();
    let sha = forge.commit(REPO, "fix", "a.txt", "x").unwrap();
    let pull = NewPullRequest {
        title: "Fix".to_owned(),
        body: String::new(),
        head: "fix".to_owned(),
        base: "main".to_owned(),
    };
    let pull = forge.open_pull_request(REPO, pull).await.unwrap();
    let neighbours = LiveNeighbours::new(app.state.clone());
    sync_sources(&neighbours.sync()).await.unwrap();
    let new = common::NewRecord {
        number: 1,
        stage: "ship",
        waiting_on: "owner",
        data: json!({}),
        events: &[],
    };
    let target = MergeTarget {
        record_id: common::record(&app.pool, &world, at(NOW), new).await,
        repo: REPO.to_owned(),
        pr: pull.number,
        head_sha: sha,
    };

    app.state.merge.merge(&target).await.unwrap();

    let merged = forge.get_pull_request(REPO, pull.number).await.unwrap();
    assert_eq!(merged.state, PullState::Merged);
    assert_eq!(app.merge.merged(), []);
}
