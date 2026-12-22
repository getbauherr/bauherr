#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use bauherr_forge::fake::Op;
use bauherr_forge::{Check, DeploymentState, ForgeError};
use bauherr_server::readiness::LastCheck;
use bauherr_server::releases::state::Staging;
use bauherr_server::releases::{Checks, LiveVersion, PastVersion, checks_of, live_version_of};
use common::{REPO, at};
use releases_support::{Merge, Rig, VERSION, deployment};
use sqlx::PgPool;
use writer_support::failing;

fn release(rig: &Rig, tag: &str, made: &str, body: &str) -> String {
    let forge = rig.forge();
    let sha = forge
        .commit(REPO, "main", &format!("{tag}.txt"), tag)
        .unwrap();
    forge.set_commit_date(REPO, &sha, at(made));
    forge.add_release(REPO, tag, &sha, body, Some(at(made)));
    sha
}

async fn merged(
    rig: &Rig,
    number: i32,
    title: &str,
    merged_at: &str,
    visible: bool,
    accepted: bool,
) {
    let merge = Merge {
        tag: if visible { "visible" } else { "internal" },
        merged_at,
        accepted,
        ..Merge::visible(title, number)
    };
    rig.merge(merge).await;
}

fn twenty_five_releases(rig: &Rig) {
    for n in 1..=25 {
        release(
            rig,
            &format!("v0.{n}.0"),
            &format!("2026-10-{n:02}T10:00:00Z"),
            "",
        );
    }
}

#[sqlx::test]
async fn the_page_shows_production_staging_what_is_ready_and_past_versions_from_stored_state(
    pool: PgPool,
) {
    let rig = Rig::new(pool).await;
    release(&rig, "v0.4.0", "2026-11-05T10:00:00Z", "");
    release(&rig, "v0.5.0", "2026-11-10T10:00:00Z", "Notes of five");
    let production = release(&rig, "v0.6.0", "2026-11-19T10:00:00Z", "Notes of six");
    let forge = rig.forge();
    let live = deployment(&production, "https://example.com", DeploymentState::Success);
    forge.set_deployment(REPO, "production", Some(live));
    let staging = forge.commit(REPO, "main", "next.txt", "next").unwrap();
    let next = deployment(
        &staging,
        "https://staging.example.com",
        DeploymentState::Success,
    );
    forge.set_deployment(REPO, "staging", Some(next));
    let passed = Check {
        name: "ci".to_owned(),
        status: "completed".to_owned(),
        conclusion: Some("success".to_owned()),
        ..Check::default()
    };
    forge.set_checks(REPO, &staging, vec![passed]);
    merged(&rig, 1, "Early", "2026-11-07T10:00:00Z", true, true).await;
    merged(&rig, 2, "Middle", "2026-11-12T10:00:00Z", false, true).await;
    merged(&rig, 3, "Newest", "2026-11-21T10:00:00Z", true, true).await;
    merged(&rig, 4, "Newer", "2026-11-22T10:00:00Z", false, true).await;
    rig.refresh().await;
    let calls = forge.calls().len();

    let view = rig.page().await;

    assert_eq!(forge.calls().len(), calls);
    let shown = view.production.unwrap();
    let released = (Some("v0.6.0"), Some("2026-11-19T10:00:00.000Z"));
    assert_eq!((shown.tag.as_deref(), shown.at.as_deref()), released);
    let checked = Staging {
        sha: staging,
        checks: Checks::Passing,
    };
    assert_eq!(view.staging, Some(checked));
    let ready = view.ready.unwrap();
    let titles: Vec<&str> = ready
        .tickets
        .iter()
        .map(|ticket| ticket.title.as_str())
        .collect();
    assert_eq!((ready.since.as_deref(), ready.visible), (Some("v0.6.0"), 1));
    assert_eq!(titles, ["Newer", "Newest"]);
    let past = |version: &PastVersion| {
        let (notes, url) = (version.notes.is_some(), version.url.is_some());
        (version.tag.clone(), version.changes, notes, url)
    };
    let expected = [
        ("v0.6.0", 1, true, true),
        ("v0.5.0", 1, true, true),
        ("v0.4.0", 0, false, true),
    ]
    .map(|(tag, changes, notes, url)| (tag.to_owned(), changes, notes, url));
    assert_eq!(view.past.iter().map(past).collect::<Vec<_>>(), expected);
}

#[sqlx::test]
async fn a_tag_without_a_release_counts_and_what_is_not_accepted_yet_is_marked(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let sha = rig
        .forge()
        .commit(REPO, "main", "tagged.txt", "tagged")
        .unwrap();
    rig.forge()
        .set_commit_date(REPO, &sha, at("2026-11-10T10:00:00Z"));
    rig.forge().add_tag(REPO, "v0.3.0", Some(&sha));
    merged(&rig, 1, "Before", "2026-11-05T10:00:00Z", true, true).await;
    merged(
        &rig,
        2,
        "After accepted",
        "2026-11-12T10:00:00Z",
        true,
        true,
    )
    .await;
    merged(
        &rig,
        3,
        "After waiting",
        "2026-11-15T10:00:00Z",
        false,
        false,
    )
    .await;
    rig.refresh().await;
    let view = rig.page().await;
    let ready = view.ready.unwrap();
    let tickets: Vec<(&str, bool)> = ready
        .tickets
        .iter()
        .map(|ticket| (ticket.title.as_str(), ticket.accepted_at.is_some()))
        .collect();
    assert_eq!((ready.since.as_deref(), ready.visible), (Some("v0.3.0"), 1));
    assert_eq!(
        tickets,
        [("After waiting", false), ("After accepted", true)]
    );
    let tagged = PastVersion {
        tag: "v0.3.0".to_owned(),
        at: Some("2026-11-10T10:00:00.000Z".to_owned()),
        changes: 1,
        notes: None,
        url: None,
    };
    assert_eq!(view.past, [tagged]);
}

#[sqlx::test]
async fn the_highest_version_is_the_last_one_when_the_forge_has_more_than_twenty(pool: PgPool) {
    let rig = Rig::new(pool).await;
    twenty_five_releases(&rig);
    merged(
        &rig,
        1,
        "Already released",
        "2026-10-24T12:00:00Z",
        true,
        true,
    )
    .await;
    merged(
        &rig,
        2,
        "Not released yet",
        "2026-11-20T12:00:00Z",
        true,
        true,
    )
    .await;
    rig.refresh().await;
    let view = rig.page().await;
    let ready = view.ready.unwrap();
    assert_eq!(ready.since.as_deref(), Some("v0.25.0"));
    assert_eq!(ready.tickets.len(), 1);
    assert_eq!(ready.tickets[0].title, "Not released yet");
    assert_eq!(view.past[0].tag, "v0.25.0");
}

#[sqlx::test]
async fn the_oldest_listed_version_counts_from_the_next_older_one(pool: PgPool) {
    let rig = Rig::new(pool).await;
    twenty_five_releases(&rig);
    merged(&rig, 1, "Two", "2026-10-02T12:00:00Z", true, true).await;
    merged(&rig, 2, "Three", "2026-10-03T12:00:00Z", true, true).await;
    merged(&rig, 3, "Five", "2026-10-05T12:00:00Z", true, true).await;
    rig.refresh().await;
    let view = rig.page().await;
    assert_eq!(view.past.len(), 20);
    let oldest = &view.past[19];
    assert_eq!((oldest.tag.as_str(), oldest.changes), ("v0.6.0", 1));
}

#[sqlx::test]
async fn a_repository_that_was_never_checked_has_no_check_and_no_releases(pool: PgPool) {
    let rig = Rig::new(pool).await;
    sqlx::query("UPDATE ticket_sources SET facts_at = NULL")
        .execute(&rig.app.pool)
        .await
        .unwrap();
    let view = rig.page().await;
    assert_eq!((view.ready, view.check), (None, None));
}

#[sqlx::test]
async fn a_failed_check_keeps_its_time_and_error_until_the_next_check_works(pool: PgPool) {
    let rig = Rig::new(pool).await;
    rig.app.clock.set(at("2026-11-26T08:00:00Z"));
    let denied = ForgeError::Rejected {
        message: "Bad credentials".to_owned(),
        status: 403,
    };
    rig.forge().fail(failing(Op::GetRepository, denied, None));
    assert_eq!(rig.refresh().await.errors.len(), 1);
    let failed = rig.page().await;
    let check = failed.check.unwrap();
    assert_eq!(failed.ready, None);
    assert_eq!(check.at, "2026-11-26T08:00:00.000Z");
    assert!(check.error.unwrap().contains("Bad credentials"));

    rig.forge().clear_failures();
    rig.app.clock.set(at("2026-11-26T09:00:00Z"));
    assert_eq!(rig.refresh().await.errors, Vec::<String>::new());
    let fine = rig.page().await;
    let worked = LastCheck {
        at: "2026-11-26T09:00:00.000Z".to_owned(),
        error: None,
    };
    assert_eq!(fine.check, Some(worked));
    assert!(fine.ready.is_some());
}

#[sqlx::test]
async fn a_ticket_is_live_in_the_release_that_published_it(pool: PgPool) {
    let rig = Rig::setup(pool, true, true).await;
    let first = rig.start().await;
    let record = first.tickets[0].record_id;
    let workspace = rig.world.workspace;
    let live = |workspace| live_version_of(&rig.app.pool, workspace, record);
    assert_eq!(live(workspace).await.unwrap(), None);
    rig.deployed(DeploymentState::Success);
    let done = rig.advance(first.id).await;
    let published = LiveVersion {
        version: VERSION.to_owned(),
        notes: done.steps[4].link.clone(),
        at: "2026-11-25T12:00:00.000Z".to_owned(),
    };
    assert!(published.notes.is_some());
    assert_eq!(live(workspace).await.unwrap(), Some(published));
    assert_eq!(live(workspace + 999).await.unwrap(), None);
}

#[test]
fn checks_pass_only_when_every_one_completed_with_a_passing_conclusion() {
    let check = |status: &str, conclusion: Option<&str>| Check {
        name: "ci".to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        ..Check::default()
    };
    let passed = |conclusion| check("completed", Some(conclusion));
    let table = [
        (vec![], Checks::None),
        (
            vec![passed("failure"), check("in_progress", None)],
            Checks::Running,
        ),
        (
            vec![passed("success"), passed("neutral"), passed("skipped")],
            Checks::Passing,
        ),
        (vec![passed("success"), passed("failure")], Checks::Failing),
        (vec![check("completed", None)], Checks::Failing),
    ];
    for (checks, expected) in table {
        assert_eq!(checks_of(&checks), expected, "{checks:?}");
    }
}
