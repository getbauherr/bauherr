#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "mirror_support/fixtures.rs"]
mod fixtures;

use bauherr_core::events::AppEvent;
use bauherr_core::fold::fold;
use bauherr_core::intake::ItemState;
use bauherr_core::state::{Checks, FoldOptions};
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_server::mirror::react::{
    ReactCheck, ReactInput, ReactItem, checks_finished, checks_state, issue_closed, pull_merged,
    react, reporter_replied,
};
use fixtures::*;
use serde_json::json;

#[test]
fn the_reporter_replied_with_a_newer_comment_of_their_own_while_the_ticket_waits() {
    let waiting = [e("intake.asked")];
    let answered = [e("intake.asked"), e("reporter.replied")];
    let disclosed = format!("  {DISCLOSURE}\n\nstatus");
    let cases = vec![
        (
            "the reporter",
            asking(&waiting, reply("jo", "here you go", AFTER)),
            true,
        ),
        (
            "another person",
            asking(&waiting, reply("eve", "here you go", AFTER)),
            false,
        ),
        (
            "the factory",
            asking(&waiting, reply("jo", &disclosed, AFTER)),
            false,
        ),
        (
            "before the question",
            asking(&waiting, reply("jo", "x", "2026-11-09T10:00:00Z")),
            false,
        ),
        (
            "at the question",
            asking(&waiting, reply("jo", "x", "2026-11-10T10:00:00Z")),
            false,
        ),
        (
            "not waiting",
            asking(&answered, reply("jo", "x", AFTER)),
            false,
        ),
        (
            "no question posted",
            ReactInput {
                posted_at: None,
                ..asking(&waiting, reply("jo", "x", AFTER))
            },
            false,
        ),
    ];
    for (case, input, replied) in cases {
        let expected = if replied {
            vec![AppEvent::ReporterReplied {}]
        } else {
            Vec::new()
        };
        assert_eq!(reporter_replied(&input), expected, "{case}");
    }
}

#[test]
fn checks_stand_as_their_conclusions_say_and_required_names_narrow_them() {
    use Checks::{Failed, Passed, Pending};
    let ok = Some("success");
    let bad = Some("failure");
    let cases: [(&[ReactCheck], &[&str], Checks); 11] = [
        (&[check("ci", ok)], &[], Passed),
        (&[check("ci", ok), check("ci", bad)], &[], Failed),
        (
            &[check("ci", Some("skipped")), check("ci", Some("neutral"))],
            &[],
            Passed,
        ),
        (&[check("ci", ok), check("ci", None)], &[], Pending),
        (&[check("ci", bad), check("ci", None)], &[], Pending),
        (&[], &[], Pending),
        (&[check("lint", ok)], &["lint", "test"], Pending),
        (
            &[check("lint", ok), check("test", ok)],
            &["lint", "test"],
            Passed,
        ),
        (
            &[check("lint", bad), check("test", None), check("extra", bad)],
            &["lint", "test"],
            Failed,
        ),
        (&[check("lint", ok), check("extra", bad)], &["lint"], Passed),
        (
            &[check("lint", ok), check("lint", None)],
            &["lint"],
            Pending,
        ),
    ];
    for (checks, required, state) in cases {
        let required: Vec<String> = required.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(
            checks_state(checks, &required),
            state,
            "{checks:?} {required:?}"
        );
    }
}

#[test]
fn checks_finish_once_for_the_head_of_the_patch() {
    let verifying =
        |pull: Option<ReactItem>, events: &[AppEvent], checks: &[ReactCheck]| ReactInput {
            checks: checks.to_vec(),
            ..with_pull(events, pull)
        };
    let passed = [check("ci", Some("success"))];
    let failed = [check("ci", Some("failure"))];
    let finished = |passed| {
        vec![AppEvent::ChecksFinished {
            patch_id: "p1".to_owned(),
            passed,
        }]
    };
    let recorded = then(in_verify(), [e("checks.finished")]);
    let cases = vec![
        (
            "passed",
            verifying(open_pull(), &in_verify(), &passed),
            finished(true),
        ),
        (
            "failed",
            verifying(open_pull(), &in_verify(), &failed),
            finished(false),
        ),
        (
            "none reported",
            verifying(open_pull(), &in_verify(), &[]),
            vec![],
        ),
        (
            "another head",
            verifying(Some(pull(ItemState::Open, "other")), &in_verify(), &passed),
            vec![],
        ),
        (
            "no pull request",
            verifying(None, &in_verify(), &passed),
            vec![],
        ),
        (
            "already recorded",
            verifying(open_pull(), &recorded, &passed),
            vec![],
        ),
    ];
    for (case, input, expected) in cases {
        assert_eq!(checks_finished(&input), expected, "{case}");
    }
    let mut not_required = verifying(open_pull(), &in_verify(), &passed);
    let options = FoldOptions {
        required_checks: false,
        ..FoldOptions::default()
    };
    not_required.state = fold(&in_verify(), options);
    assert_eq!(checks_finished(&not_required), []);
}

#[test]
fn a_merged_pull_request_is_taken_at_ship_and_for_an_adopted_one_at_verify() {
    let merged = vec![AppEvent::ShipMerged {
        sha: "m1".to_owned(),
    }];
    let unknown_commit = Some(pull(ItemState::Merged, "h1")).map(|pull| ReactItem {
        merge_sha: None,
        ..pull
    });
    let recorded = then(in_ship(), [e("ship.merged")]);
    let cases = vec![
        (
            "shipping",
            with_pull(&in_ship(), merged_pull()),
            merged.clone(),
        ),
        (
            "already recorded",
            with_pull(&recorded, merged_pull()),
            vec![],
        ),
        ("still open", with_pull(&in_ship(), open_pull()), vec![]),
        (
            "no merge commit",
            with_pull(&in_ship(), unknown_commit),
            vec![],
        ),
        ("in Verify", with_pull(&in_verify(), merged_pull()), vec![]),
        (
            "adopted, in Verify",
            with_pull(&adopted(), merged_pull()),
            merged,
        ),
    ];
    for (case, input, expected) in cases {
        assert_eq!(pull_merged(&input), expected, "{case}");
    }
}

#[test]
fn an_issue_closed_by_someone_else_closes_the_ticket_until_it_is_settled() {
    let ours = then(in_brief(), [e("intake.closed")]);
    let closed = then(in_brief(), [e("ticket.closed")]);
    let adopted_open = ReactInput {
        pull: open_pull(),
        ..closed_issue(&adopted())
    };
    let cases = vec![
        ("closed on the forge", closed_issue(&in_brief()), true),
        ("still open", input(&in_brief()), false),
        ("the Ticket is closed", closed_issue(&closed), false),
        ("the factory closed it", closed_issue(&ours), false),
        ("past the merge stage", closed_issue(&in_ship()), false),
        ("adopted, pull request open", adopted_open, true),
    ];
    for (case, input, closes) in cases {
        let expected = if closes {
            closed_on_forge()
        } else {
            Vec::new()
        };
        assert_eq!(issue_closed(&input), expected, "{case}");
    }
}

#[test]
fn a_ticket_sent_back_after_its_merge_is_not_closed_by_its_closed_issue() {
    let sent_back = then(in_ship(), [e("ship.merged"), e("result.sent-back")]);
    let rebuilt = then(sent_back.clone(), [e("build.submitted")]);
    let twice = then(rebuilt.clone(), [e("result.sent-back")]);

    for events in [&sent_back, &rebuilt, &twice] {
        assert_eq!(react(&closed_issue(events)), []);
    }
    let accepted = then(rebuilt, [e("result.accepted")]);
    assert!(!fold(&accepted, FoldOptions::default()).sent_back_after_merge);
}

#[test]
fn a_closed_ticket_reacts_only_by_being_restored_when_its_issue_is_open_again() {
    let restored = vec![AppEvent::TicketRestored {}];
    let written = |input: ReactInput| ReactInput {
        close_written: true,
        ..input
    };
    let on_forge = closed_as("closed-on-forge");
    let archived = closed_as("archived");
    let adopted_closed = then(
        adopted(),
        [ev("ticket.closed", json!({ "reason": "closed-on-forge" }))],
    );
    let merged_meanwhile = ReactInput {
        pull: merged_pull(),
        ..written(closed_issue(&archived))
    };
    let cases = vec![
        (
            "closed on the forge, open again",
            input(&on_forge),
            restored.clone(),
        ),
        (
            "closed on the forge, still closed",
            closed_issue(&on_forge),
            vec![],
        ),
        (
            "adopted, its pull request closed",
            with_pull(&adopted_closed, Some(pull(ItemState::Closed, "h1"))),
            vec![],
        ),
        (
            "archived, close written, open again",
            written(input(&archived)),
            restored,
        ),
        (
            "archived, still closed",
            written(closed_issue(&archived)),
            vec![],
        ),
        (
            "archived, the factory wrote no close",
            input(&archived),
            vec![],
        ),
        ("archived, nothing else counts", merged_meanwhile, vec![]),
        ("discarded", input(&closed_as("discarded")), vec![]),
    ];
    for (case, input, expected) in cases {
        assert_eq!(react(&input), expected, "{case}");
    }
}

#[test]
fn a_close_seen_on_the_forge_is_the_only_event_and_else_every_reaction_counts() {
    let waiting = [e("intake.asked")];
    let closing = ReactInput {
        issue: item(ItemState::Closed),
        ..asking(&waiting, reply("jo", "here you go", AFTER))
    };
    assert_eq!(react(&closing), closed_on_forge());

    let mut both = asking(
        &then(in_verify(), waiting),
        reply("jo", "here you go", AFTER),
    );
    both.pull = conflicting("h1");
    both.checks = vec![check("ci", Some("success"))];
    assert_eq!(
        react(&both),
        [
            AppEvent::ReporterReplied {},
            AppEvent::ChecksFinished {
                patch_id: "p1".to_owned(),
                passed: true
            },
            AppEvent::PullConflicted {
                patch_id: "p1".to_owned(),
                base: "main".to_owned()
            },
        ]
    );
    assert_eq!(react(&input(&[start("intake", "r1")])), []);
}
