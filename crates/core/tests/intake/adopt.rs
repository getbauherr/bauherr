use bauherr_core::events::AppEvent;
use bauherr_core::intake::{
    AdoptRow, AdoptablePull, Adoption, AdoptionCandidate, ItemState, LinkedIssue, adopted_source,
    adoption, adoptions, pull_adopted,
};
use bauherr_core::record::schema::SourceForge;

use crate::support::at;

fn pull() -> AdoptablePull {
    AdoptablePull {
        state: ItemState::Open,
        draft: false,
        gone: false,
        author_is_bot: false,
        author_trusted: true,
        created_at: at("2026-05-01T00:00:00Z"),
        connected_at: Some(at("2026-06-01T00:00:00Z")),
        head_sha: "abc1234".to_owned(),
    }
}

fn issue(number: i64) -> LinkedIssue {
    LinkedIssue {
        number,
        state: ItemState::Open,
        gone: false,
        labels: Vec::new(),
        has_record: false,
    }
}

fn excluded() -> Vec<String> {
    vec!["wontfix".to_owned()]
}

fn skipped(reason: &'static str) -> Adoption {
    Adoption::Skip { reason }
}

#[test]
fn adopts_a_pull_request_that_closes_one_open_issue_and_was_opened_before_connecting() {
    assert_eq!(
        adoption(&pull(), &[issue(7)], &excluded()),
        Adoption::Adopt { issue: 7 }
    );
}

#[test]
fn skips_a_pull_request_in_the_order_of_the_rules() {
    let cases = [
        (
            "closed",
            AdoptablePull {
                state: ItemState::Closed,
                ..pull()
            },
        ),
        (
            "closed",
            AdoptablePull {
                state: ItemState::Merged,
                ..pull()
            },
        ),
        (
            "draft",
            AdoptablePull {
                draft: true,
                ..pull()
            },
        ),
        (
            "gone",
            AdoptablePull {
                gone: true,
                ..pull()
            },
        ),
        (
            "no-head-commit",
            AdoptablePull {
                head_sha: String::new(),
                ..pull()
            },
        ),
        (
            "bot",
            AdoptablePull {
                author_is_bot: true,
                ..pull()
            },
        ),
        (
            "outside-author",
            AdoptablePull {
                author_trusted: false,
                ..pull()
            },
        ),
        (
            "opened-after-connect",
            AdoptablePull {
                created_at: at("2026-06-02T00:00:00Z"),
                ..pull()
            },
        ),
        (
            "opened-after-connect",
            AdoptablePull {
                created_at: at("2026-06-01T00:00:00Z"),
                ..pull()
            },
        ),
        (
            "opened-after-connect",
            AdoptablePull {
                connected_at: None,
                ..pull()
            },
        ),
        (
            "closed",
            AdoptablePull {
                state: ItemState::Closed,
                draft: true,
                ..pull()
            },
        ),
    ];
    for (reason, pull) in cases {
        assert_eq!(
            adoption(&pull, &[issue(7)], &excluded()),
            skipped(reason),
            "{reason}"
        );
    }
}

#[test]
fn skips_a_pull_request_that_names_no_open_issue() {
    for linked in [
        vec![],
        vec![LinkedIssue {
            state: ItemState::Closed,
            ..issue(7)
        }],
        vec![LinkedIssue {
            gone: true,
            ..issue(7)
        }],
    ] {
        assert_eq!(
            adoption(&pull(), &linked, &excluded()),
            skipped("no-open-issue")
        );
    }
}

#[test]
fn counts_only_open_issues_when_it_looks_for_several() {
    assert_eq!(
        adoption(&pull(), &[issue(7), issue(8)], &excluded()),
        skipped("several-issues")
    );
    let one_closed = [
        issue(7),
        LinkedIssue {
            state: ItemState::Closed,
            ..issue(8)
        },
    ];
    assert_eq!(
        adoption(&pull(), &one_closed, &excluded()),
        Adoption::Adopt { issue: 7 }
    );
}

#[test]
fn skips_an_issue_with_an_excluded_label_or_with_a_ticket() {
    let labelled = LinkedIssue {
        labels: vec!["bug".to_owned(), "wontfix".to_owned()],
        ..issue(7)
    };
    assert_eq!(
        adoption(&pull(), &[labelled], &excluded()),
        skipped("excluded-label")
    );
    let known = LinkedIssue {
        has_record: true,
        ..issue(7)
    };
    assert_eq!(
        adoption(&pull(), &[known], &excluded()),
        skipped("has-record")
    );
}

fn row(repo: &str, workspace: i64, linked: Vec<LinkedIssue>) -> AdoptRow {
    AdoptRow {
        workspace,
        repo: repo.to_owned(),
        pull: pull(),
        linked,
        excluded_labels: excluded(),
    }
}

#[test]
fn lets_the_oldest_pull_request_adopt_an_issue_and_skips_the_rest() {
    let rows = [
        row("acme/app", 1, vec![issue(7)]),
        row("acme/app", 1, vec![issue(7), issue(8)]),
        row("acme/app", 1, vec![issue(7)]),
        row("acme/app", 2, vec![issue(7)]),
        row("acme/other", 1, vec![issue(7)]),
        row("acme/app", 1, vec![issue(9)]),
    ];
    assert_eq!(adoptions(&rows), [(0, 7), (3, 7), (4, 7), (5, 9)]);
}

fn candidate() -> AdoptionCandidate {
    AdoptionCandidate {
        forge: SourceForge::Gitlab,
        repo: "acme/app".to_owned(),
        pr: 12,
        head_sha: "abc1234".to_owned(),
        issue: 7,
        issue_author: "eve".to_owned(),
        issue_trusted: false,
        issue_created_at: at("2026-05-01T00:00:00Z"),
        connected_at: Some(at("2026-06-01T00:00:00Z")),
    }
}

#[test]
fn makes_the_issue_the_source_and_the_pull_request_the_first_event() {
    let source = adopted_source(&candidate());
    assert_eq!(
        (
            source.number,
            source.reporter.as_str(),
            source.external,
            source.backlog
        ),
        (7, "eve", true, true)
    );
    assert_eq!(source.adopted.map(|adopted| adopted.pr), Some(12));
    assert_eq!(
        pull_adopted(&candidate()),
        AppEvent::PullAdopted {
            pr: 12,
            head_sha: "abc1234".to_owned(),
            patch_id: "adopted:abc1234".to_owned()
        }
    );
}
