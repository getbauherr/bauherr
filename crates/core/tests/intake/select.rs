use std::collections::HashMap;

use bauherr_core::intake::{
    Action, Admitted, Candidate, INTAKE_LABEL, IntakeItem, IntakeSettings, ItemKind, ItemState,
    Selection, classify, is_backlog, pacing_refusal, select,
};
use bauherr_core::record::schema::SourceForge;

use crate::support::at;

fn item() -> IntakeItem {
    IntakeItem {
        kind: ItemKind::Issue,
        state: ItemState::Open,
        gone: false,
        author: "jo".to_owned(),
        author_trusted: true,
        author_is_bot: false,
        labels: Vec::new(),
        assignees: Vec::new(),
    }
}

fn outsider() -> IntakeItem {
    IntakeItem {
        author_trusted: false,
        author: "eve".to_owned(),
        ..item()
    }
}

fn settings() -> IntakeSettings {
    IntakeSettings {
        excluded_labels: vec!["wontfix".to_owned()],
        outside_issues_per_day: 2,
    }
}

fn picked(item: &IntakeItem, admitted: &[(&str, i64)]) -> (Action, &'static str) {
    let admitted: HashMap<String, i64> = admitted
        .iter()
        .map(|(author, count)| ((*author).to_owned(), *count))
        .collect();
    let Selection { action, reason } = select(item, &settings(), &admitted);
    (action, reason)
}

#[test]
fn enters_an_open_issue_of_a_trusted_author() {
    assert_eq!(picked(&item(), &[]), (Action::Enter, "trusted-author"));
    assert_eq!(
        picked(&item(), &[("jo", 99)]),
        (Action::Enter, "trusted-author")
    );
}

#[test]
fn skips_in_the_order_of_the_rules() {
    let cases = [
        (
            "not-an-issue",
            IntakeItem {
                kind: ItemKind::Pr,
                ..item()
            },
        ),
        (
            "closed",
            IntakeItem {
                state: ItemState::Closed,
                ..item()
            },
        ),
        (
            "closed",
            IntakeItem {
                state: ItemState::Merged,
                ..item()
            },
        ),
        (
            "gone",
            IntakeItem {
                gone: true,
                ..item()
            },
        ),
        (
            "bot",
            IntakeItem {
                author_is_bot: true,
                ..item()
            },
        ),
        (
            "assigned",
            IntakeItem {
                assignees: vec!["sam".to_owned()],
                ..item()
            },
        ),
        (
            "excluded-label",
            IntakeItem {
                labels: vec!["bug".to_owned(), "wontfix".to_owned()],
                ..item()
            },
        ),
        (
            "not-an-issue",
            IntakeItem {
                kind: ItemKind::Pr,
                state: ItemState::Closed,
                gone: true,
                ..item()
            },
        ),
        (
            "gone",
            IntakeItem {
                gone: true,
                author_is_bot: true,
                ..item()
            },
        ),
    ];
    for (reason, item) in cases {
        assert_eq!(picked(&item, &[]), (Action::Skip, reason));
    }
}

#[test]
fn skips_an_admitted_outsider_that_is_assigned() {
    let labelled = IntakeItem {
        labels: vec![INTAKE_LABEL.to_owned()],
        assignees: vec!["sam".to_owned()],
        ..outsider()
    };
    assert_eq!(picked(&labelled, &[]).0, Action::Skip);
}

#[test]
fn holds_an_outsider_without_the_label_and_admits_one_with_it() {
    assert_eq!(picked(&outsider(), &[]), (Action::Hold, "outside-author"));
    let labelled = IntakeItem {
        labels: vec![INTAKE_LABEL.to_owned()],
        ..outsider()
    };
    assert_eq!(picked(&labelled, &[]), (Action::Enter, "intake-label"));
}

#[test]
fn holds_an_admitted_outsider_over_the_daily_budget_per_author() {
    let labelled = IntakeItem {
        labels: vec![INTAKE_LABEL.to_owned()],
        ..outsider()
    };
    assert_eq!(picked(&labelled, &[("eve", 1)]).0, Action::Enter);
    assert_eq!(picked(&labelled, &[("eve", 2)]), (Action::Hold, "budget"));
    assert_eq!(picked(&labelled, &[("other", 9)]).0, Action::Enter);
}

fn candidate(product: i64, number: i64, item: IntakeItem, readiness: Option<&str>) -> Candidate {
    Candidate {
        product,
        forge: SourceForge::Github,
        repo: "acme/app".to_owned(),
        number,
        created_at: at("2026-11-01T10:00:00Z"),
        connected_at: Some(at("2026-11-10T10:00:00Z")),
        imported: true,
        readiness: readiness.map(str::to_owned),
        item,
        settings: settings(),
    }
}

fn labelled(author: &str) -> IntakeItem {
    IntakeItem {
        author: author.to_owned(),
        labels: vec![INTAKE_LABEL.to_owned()],
        ..outsider()
    }
}

#[test]
fn counts_the_outsiders_entered_in_one_batch_against_their_budget() {
    let batch = vec![
        candidate(1, 1, labelled("eve"), None),
        candidate(1, 2, labelled("eve"), None),
        candidate(1, 3, labelled("eve"), None),
        candidate(1, 4, labelled("sam"), None),
        candidate(2, 5, labelled("eve"), None),
    ];
    let admitted: Admitted = HashMap::from([(1, HashMap::from([("eve".to_owned(), 0)]))]);
    let actions: Vec<(i64, Action)> = classify(batch, admitted)
        .iter()
        .map(|(c, s)| (c.number, s.action))
        .collect();
    assert_eq!(
        actions,
        [
            (1, Action::Enter),
            (2, Action::Enter),
            (3, Action::Hold),
            (4, Action::Enter),
            (5, Action::Enter)
        ]
    );
}

#[test]
fn counts_the_outsiders_already_admitted_today() {
    let admitted: Admitted = HashMap::from([(1, HashMap::from([("eve".to_owned(), 2)]))]);
    let classified = classify(vec![candidate(1, 1, labelled("eve"), None)], admitted);
    assert_eq!(
        classified[0].1,
        Selection {
            action: Action::Hold,
            reason: "budget"
        }
    );
}

#[test]
fn takes_an_issue_the_factory_asked_for_as_trusted_and_not_as_a_bot() {
    let bot = IntakeItem {
        author_is_bot: true,
        ..outsider()
    };
    let classified = classify(
        vec![candidate(1, 1, bot, Some("ci-check"))],
        Admitted::new(),
    );
    let (candidate, selection) = &classified[0];
    assert_eq!(
        *selection,
        Selection {
            action: Action::Enter,
            reason: "trusted-author"
        }
    );
    assert!(candidate.asked_by_factory());
    let source = candidate.source();
    assert!(!source.external);
    assert_eq!(source.readiness.as_deref(), Some("ci-check"));
}

#[test]
fn builds_the_source_of_a_backlog_issue() {
    let source = candidate(1, 7, outsider(), None).source();
    assert_eq!(
        (
            source.number,
            source.reporter.as_str(),
            source.external,
            source.backlog
        ),
        (7, "eve", true, true)
    );
    assert!(source.adopted.is_none() && source.readiness.is_none());
    assert!(is_backlog(
        at("2026-11-01T00:00:00Z"),
        Some(at("2026-11-02T00:00:00Z"))
    ));
    assert!(!is_backlog(
        at("2026-11-02T00:00:00Z"),
        Some(at("2026-11-02T00:00:00Z"))
    ));
    assert!(!is_backlog(at("2026-11-01T00:00:00Z"), None));
}

#[test]
fn refuses_a_backlog_brief_over_the_limit() {
    assert_eq!(pacing_refusal(4, None), None);
    assert_eq!(
        pacing_refusal(5, None).as_deref(),
        Some("5 Brief cards of backlog tickets wait on the owner (limit 5)")
    );
    assert_eq!(pacing_refusal(5, Some(6)), None);
    assert_eq!(
        pacing_refusal(2, Some(2)).as_deref(),
        Some("2 Brief cards of backlog tickets wait on the owner (limit 2)")
    );
}
