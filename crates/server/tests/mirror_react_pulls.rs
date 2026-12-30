#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "mirror_support/fixtures.rs"]
mod fixtures;

use bauherr_core::events::{AppEvent, StallReason};
use bauherr_core::intake::ItemState;
use bauherr_server::mirror::react::{
    DeployCheck, DeployWait, ReactInput, ReactItem, deploy_finished, pull_conflicted, react,
};
use chrono::TimeDelta;
use fixtures::*;

#[test]
fn an_adopted_ticket_follows_its_pull_request() {
    let moved = vec![AppEvent::PullAdopted {
        pr: 12,
        head_sha: "h2".to_owned(),
        patch_id: "adopted:h2".to_owned(),
    }];
    let merged = vec![AppEvent::ShipMerged {
        sha: "m1".to_owned(),
    }];
    let other_head = || Some(pull(ItemState::Open, "h2"));
    let closed = || Some(pull(ItemState::Closed, "h1"));
    let merged_and_closed = ReactInput {
        pull: merged_pull(),
        ..closed_issue(&adopted())
    };
    let cases = vec![
        ("the head moved", with_pull(&adopted(), other_head()), moved),
        (
            "the head is the adopted one",
            with_pull(&adopted(), open_pull()),
            vec![],
        ),
        (
            "the pull request is gone",
            with_pull(&adopted(), None),
            vec![],
        ),
        (
            "an ordinary Ticket, head moved",
            with_pull(&in_verify(), other_head()),
            vec![],
        ),
        (
            "closed without a merge",
            with_pull(&adopted(), closed()),
            closed_on_forge(),
        ),
        (
            "an ordinary Ticket, pull request closed",
            with_pull(&in_verify(), closed()),
            vec![],
        ),
        (
            "merged by a person, issue closed with it",
            merged_and_closed,
            merged,
        ),
    ];
    for (case, input, expected) in cases {
        assert_eq!(react(&input), expected, "{case}");
    }
}

#[test]
fn a_conflict_is_named_once_per_patch_in_verify_and_in_ship_before_the_merge() {
    let conflicted = || {
        vec![AppEvent::PullConflicted {
            patch_id: "p1".to_owned(),
            base: "main".to_owned(),
        }]
    };
    let clean = Some(ReactItem {
        conflicts: false,
        ..conflicting("h1").unwrap()
    });
    let known = then(in_verify(), [e("pull.conflicted")]);
    let merged = then(in_ship(), [e("ship.merged")]);
    let cases = vec![
        (
            "in Verify",
            with_pull(&in_verify(), conflicting("h1")),
            conflicted(),
        ),
        (
            "in Ship",
            with_pull(&in_ship(), conflicting("h1")),
            conflicted(),
        ),
        (
            "pushed again after the submit",
            with_pull(&in_verify(), conflicting("later")),
            conflicted(),
        ),
        (
            "already known",
            with_pull(&known, conflicting("h1")),
            vec![],
        ),
        ("no conflict", with_pull(&in_verify(), clean), vec![]),
        ("no pull request", with_pull(&in_verify(), None), vec![]),
        (
            "after the merge",
            with_pull(&merged, conflicting("h1")),
            vec![],
        ),
        (
            "in Build",
            with_pull(&in_build(), conflicting("h1")),
            vec![],
        ),
        (
            "adopted, another head conflicts",
            with_pull(&adopted(), conflicting("h2")),
            vec![],
        ),
    ];
    for (case, input, expected) in cases {
        assert_eq!(pull_conflicted(&input), expected, "{case}");
    }
}

const SINCE: &str = "2026-11-20T10:00:00Z";
const SEEN_BEFORE: &str = "2026-11-20T09:59:00Z";
const SEEN_AFTER: &str = "2026-11-20T10:05:00Z";

fn deploy_check(name: &str, conclusion: Option<&str>, updated_at: &str) -> DeployCheck {
    let check = check(name, conclusion);
    DeployCheck {
        name: check.name,
        status: check.status,
        conclusion: check.conclusion,
        updated_at: at(updated_at),
    }
}

fn waiting_for(names: &[&str], minutes: i64, checks: &[DeployCheck]) -> ReactInput {
    let merged = then(in_ship(), [e("ship.merged")]);
    ReactInput {
        deploy: Some(DeployWait {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            since: at(SINCE),
            limit_minutes: 60,
            now: at(SINCE) + TimeDelta::minutes(minutes),
            checks: checks.to_vec(),
        }),
        ..input(&merged)
    }
}

#[test]
fn a_deployment_finishes_by_its_named_checks_or_stalls() {
    let ok = |name| deploy_check(name, Some("success"), SEEN_AFTER);
    let bad = |name| deploy_check(name, Some("failure"), SEEN_AFTER);
    let old_failure = deploy_check("deploy", Some("failure"), SEEN_BEFORE);
    let deployed = || vec![AppEvent::ShipDeployed {}];
    let stalled = |reason, checks: &[&str]| {
        vec![AppEvent::ShipDeployStalled {
            reason,
            checks: checks.iter().map(|name| (*name).to_owned()).collect(),
        }]
    };
    let both = ["deploy", "smoke"];
    let one = ["deploy"];
    let cases = vec![
        (
            "every named check passed",
            waiting_for(&both, 1, &[ok("deploy"), ok("smoke")]),
            deployed(),
        ),
        (
            "one failed",
            waiting_for(&both, 1, &[bad("deploy"), ok("smoke")]),
            stalled(StallReason::Failed, &one),
        ),
        ("no result yet", waiting_for(&one, 1, &[]), vec![]),
        (
            "still running",
            waiting_for(&one, 1, &[deploy_check("deploy", None, SEEN_AFTER)]),
            vec![],
        ),
        (
            "a failing check that is not named",
            waiting_for(&one, 1, &[bad("lint"), ok("deploy")]),
            deployed(),
        ),
        (
            "only a check that is not named",
            waiting_for(&one, 1, &[ok("lint")]),
            vec![],
        ),
        (
            "a failure from before the wait",
            waiting_for(&one, 1, std::slice::from_ref(&old_failure)),
            vec![],
        ),
        (
            "a success from before the wait",
            waiting_for(
                &one,
                1,
                &[deploy_check("deploy", Some("success"), SEEN_BEFORE)],
            ),
            deployed(),
        ),
        (
            "overdue at the limit",
            waiting_for(&both, 60, &[ok("smoke")]),
            stalled(StallReason::Overdue, &one),
        ),
        (
            "one minute before the limit",
            waiting_for(&one, 59, &[]),
            vec![],
        ),
        (
            "an old failure counts as missing at the limit",
            waiting_for(&one, 60, &[old_failure]),
            stalled(StallReason::Overdue, &one),
        ),
        (
            "a failure wins over a late limit",
            waiting_for(&one, 90, &[bad("deploy")]),
            stalled(StallReason::Failed, &one),
        ),
    ];
    for (case, input, expected) in cases {
        assert_eq!(deploy_finished(&input), expected, "{case}");
        assert_eq!(react(&input), expected, "{case}, as part of react");
    }
    let merged = then(in_ship(), [e("ship.merged")]);
    assert_eq!(deploy_finished(&input(&merged)), []);
}
