use bauherr_core::events::{AppEvent, EventType, Stage, SuggestedChoice, Suggestion};
use bauherr_core::lifecycle::CardKind;
use bauherr_core::record::schema::{
    Axis, Criterion, CriterionStatus, Evidence, EvidenceKind, Finding, FindingStatus, RecordSource,
    RecordType, SourceForge, TicketRecord, VerifyBy, VerifyKind, empty_record,
};
use bauherr_core::runs::schema::RunStatus;
use bauherr_core::state::{Card, State};
use bauherr_core::views::decision::{decision_of, unmet_accepted};
use bauherr_core::views::failures::{FailureView, failure_summary, failures_of, plain_reason};
use bauherr_core::views::instruction_files::{
    Executor, FileRow, Reach, Warning, instruction_files_view, reach_of, warnings_of,
};
use bauherr_core::views::positions::{Position, RunRef, positions_of};

use crate::support::ev;
use serde_json::json;

fn merge(reason: &str) -> FailureView {
    FailureView {
        stage: Stage::Ship,
        run_id: "merge".to_owned(),
        reason: reason.to_owned(),
    }
}

#[test]
fn the_last_failures_are_kept_oldest_first() {
    let events: Vec<AppEvent> = (1..=4)
        .map(|n| {
            ev(
                "run.failed",
                json!({ "stage": "build", "runId": format!("r{n}"), "reason": "x" }),
            )
        })
        .collect();
    let ids: Vec<String> = failures_of(&events, 2)
        .into_iter()
        .map(|failure| failure.run_id)
        .collect();
    assert_eq!(ids, ["r3", "r4"]);
    assert_eq!(failures_of(&events, 0), Vec::<FailureView>::new());
}

#[test]
fn a_merge_that_failed_twice_on_github_asks_the_owner() {
    let reason = r#"GitHub PUT /repos/a/b/pulls/1/merge -> 405: {"message":"Pull Request is not mergeable","documentation_url":"https://docs"}"#;
    let summary = failure_summary(&[merge(reason), merge(reason)]).unwrap();
    assert_eq!(
        summary,
        "The merge on GitHub failed twice in a row. What should the factory do?"
    );
    assert_eq!(
        failure_summary(&[
            merge("x"),
            FailureView {
                run_id: "r1".to_owned(),
                ..merge("x")
            }
        ]),
        None
    );
    assert_eq!(failure_summary(&[]), None);
}

#[test]
fn a_reason_loses_its_links_and_ends_with_a_full_stop() {
    assert_eq!(plain_reason(&merge("boom at https://x.y/z")), "boom at.");
    assert_eq!(plain_reason(&merge("Already done!")), "Already done!");
    let reason = r#"GitHub PUT /x -> 422: {"message":"Draft pull requests cannot be merged"}"#;
    assert_eq!(
        plain_reason(&merge(reason)),
        "GitHub said: \"Draft pull requests cannot be merged.\""
    );
}

#[test]
fn instruction_files_reach_by_path_and_executor() {
    let cases = [
        ("AGENTS.md", Executor::Runner, Reach::Handed),
        ("CLAUDE.md", Executor::Session, Reach::Session),
        ("CLAUDE.md", Executor::Runner, Reach::NotLoaded),
        ("pkg/CLAUDE.md", Executor::Session, Reach::Session),
        (".ai/rules/a.md", Executor::Session, Reach::Session),
        (".ai/rules/", Executor::Session, Reach::NotLoaded),
        ("docs/readme.md", Executor::Session, Reach::NotLoaded),
    ];
    for (path, executor, reach) in cases {
        assert_eq!(reach_of(path, executor), reach, "{path}");
    }
}

#[test]
fn long_files_and_a_cut_agents_file_warn() {
    assert_eq!(warnings_of("a.md", 201, 0), [Warning::Long]);
    assert_eq!(warnings_of("a.md", 200, 99_999), Vec::<Warning>::new());
    assert_eq!(
        warnings_of("AGENTS.md", 300, 12_001),
        [Warning::Long, Warning::Cut]
    );
}

fn record() -> TicketRecord {
    let source = RecordSource {
        forge: SourceForge::Github,
        repo: "acme/app".to_owned(),
        number: 1,
        reporter: "maria".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    };
    let mut record = empty_record(source, RecordType::Change);
    record.criteria = (1..=3)
        .map(|n| Criterion {
            id: format!("c{n}"),
            text: format!("criterion {n}"),
            verify: VerifyBy {
                kind: VerifyKind::Manual,
                how: "look".to_owned(),
            },
            status: CriterionStatus::Open,
            proof: Vec::new(),
        })
        .collect();
    record
}

fn finding(text: &str, status: FindingStatus) -> Finding {
    Finding {
        id: "f1".to_owned(),
        axis: Axis::Spec,
        text: text.to_owned(),
        evidence: Evidence {
            kind: EvidenceKind::Test,
            pointer: "t".to_owned(),
        },
        status,
        follow_up: None,
    }
}

fn card(kind: CardKind, reason: &str, options: &[&str]) -> Card {
    Card {
        card: kind,
        reason: reason.to_owned(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        text: None,
        suggestion: None,
    }
}

fn rounds_card() -> Card {
    card(CardKind::Question, "verify-rounds", &[])
}

fn run(id: i64, stage: Stage, status: RunStatus) -> RunRef {
    RunRef { id, stage, status }
}

#[test]
fn positions_exist_only_on_the_verify_rounds_question() {
    let record = record();
    let others = [
        None,
        Some(card(CardKind::Result, "", &[])),
        Some(card(CardKind::Question, "deploy-stalled", &[])),
    ];
    for other in others {
        assert_eq!(positions_of(other.as_ref(), &record, &[], &[]), None);
    }
}

#[test]
fn positions_cap_a_long_finding_at_300_and_a_handoff_at_600() {
    let mut record = record();
    record.handoff = "h".repeat(2000);
    record.findings = vec![finding(&"f".repeat(301), FindingStatus::Open)];
    let positions = positions_of(Some(&rounds_card()), &record, &[], &[]).unwrap();
    assert_eq!(
        positions.builder,
        Some(Position {
            text: format!("{}…", "h".repeat(599)),
            cut: true
        })
    );
    assert_eq!(
        positions.verifier,
        Some(Position {
            text: format!("{}…", "f".repeat(299)),
            cut: true
        })
    );
    record.findings = vec![finding(&"f".repeat(300), FindingStatus::Open)];
    record.handoff = format!("{} ", "h".repeat(598));
    let positions = positions_of(Some(&rounds_card()), &record, &[], &[]).unwrap();
    assert_eq!(positions.verifier.map(|position| position.cut), Some(false));
    assert_eq!(positions.builder.map(|position| position.cut), Some(false));
}

#[test]
fn positions_read_the_last_live_finding_the_handoff_run_and_the_rounds() {
    let mut record = record();
    record.handoff = "Done.".to_owned();
    record.findings = vec![
        finding("old", FindingStatus::Open),
        finding("fixed", FindingStatus::Fixed),
        finding("current", FindingStatus::Fixing),
        finding("closed", FindingStatus::Fixed),
    ];
    let runs = [
        run(1, Stage::Build, RunStatus::Submitted),
        run(2, Stage::Verify, RunStatus::Submitted),
        run(3, Stage::Build, RunStatus::Failed),
        run(4, Stage::Build, RunStatus::Queued),
    ];
    let events = [
        EventType::VerifyChanges,
        EventType::BuildSubmitted,
        EventType::VerifyChanges,
    ];
    let positions = positions_of(Some(&rounds_card()), &record, &runs, &events).unwrap();
    assert_eq!(positions.rounds, 2);
    assert_eq!(positions.handoff_run_id, Some(3));
    assert_eq!(
        positions.verifier,
        Some(Position {
            text: "current".to_owned(),
            cut: false
        })
    );
    assert_eq!(
        positions.builder,
        Some(Position {
            text: "Done.".to_owned(),
            cut: false
        })
    );
    record.handoff.clear();
    record.findings.clear();
    let empty = positions_of(Some(&rounds_card()), &record, &[], &[]).unwrap();
    assert_eq!(
        (empty.verifier, empty.builder, empty.handoff_run_id),
        (None, None, None)
    );
}

fn options_of(card: &Card, record: &TicketRecord, state: &State) -> Vec<String> {
    decision_of(Some(card), record, state).unwrap().options
}

#[test]
fn the_agent_question_lists_its_options_then_own_answer_and_back_to_brief() {
    let record = record();
    let ask = card(
        CardKind::Question,
        "agent",
        &["drop-criteria", "accept-anyway", "Disk", "Memory"],
    );
    let mut state = State {
        stage: Stage::Verify,
        ..State::default()
    };
    let view = decision_of(Some(&ask), &record, &state).unwrap();
    assert_eq!(view.ask, "question:agent");
    assert_eq!(
        view.options,
        [
            "drop-criteria",
            "accept-anyway",
            "Disk",
            "Memory",
            "own-answer",
            "back-to-brief"
        ]
    );
    assert_eq!(view.recommended.as_deref(), Some("drop-criteria"));
    assert_eq!(
        view.criteria
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["c1", "c2", "c3"]
    );
    assert_eq!(view.dropped.len(), 0);
    state.stage = Stage::Ship;
    assert_eq!(
        options_of(&ask, &record, &state),
        [
            "drop-criteria",
            "accept-anyway",
            "Disk",
            "Memory",
            "own-answer"
        ]
    );
}

#[test]
fn an_agent_question_without_exits_recommends_nothing() {
    let ask = card(CardKind::Question, "agent", &["Disk", "Memory"]);
    let view = decision_of(Some(&ask), &record(), &State::default()).unwrap();
    assert_eq!(view.recommended, None);
}

#[test]
fn a_suggestion_is_recommended_with_its_criteria() {
    let record = record();
    let state = State::default();
    let mut ask = card(
        CardKind::Question,
        "agent",
        &["Disk", "drop-criteria", "accept-anyway"],
    );
    ask.suggestion = Some(Suggestion {
        choice: SuggestedChoice::DropCriteria,
        criteria: Some(vec!["c2".to_owned(), "c3".to_owned()]),
    });
    let view = decision_of(Some(&ask), &record, &state).unwrap();
    assert_eq!(view.recommended.as_deref(), Some("drop-criteria"));
    assert_eq!(
        view.suggested_criteria,
        Some(vec!["c2".to_owned(), "c3".to_owned()])
    );
    ask.suggestion = Some(Suggestion {
        choice: SuggestedChoice::AcceptAnyway,
        criteria: None,
    });
    let view = decision_of(Some(&ask), &record, &state).unwrap();
    assert_eq!(view.recommended.as_deref(), Some("accept-anyway"));
    assert_eq!(view.suggested_criteria, None);
}

#[test]
fn the_result_card_recommends_accept_and_hides_drop_on_one_criterion() {
    let mut record = record();
    let result = card(CardKind::Result, "", &[]);
    let state = State::default();
    let view = decision_of(Some(&result), &record, &state).unwrap();
    assert_eq!(view.ask, "result");
    assert_eq!(view.options, ["accept", "send-back", "drop-criteria"]);
    assert_eq!(view.recommended.as_deref(), Some("accept"));
    record.criteria.truncate(1);
    assert_eq!(
        options_of(&result, &record, &state),
        ["accept", "send-back"]
    );
    assert_eq!(decision_of(None, &record, &state), None);
}

#[test]
fn an_override_accepts_the_criteria_that_are_neither_met_nor_waived() {
    let mut record = record();
    record.criteria[1].status = CriterionStatus::Met;
    record.criteria[2].status = CriterionStatus::Waived;
    let mut state = State::default();
    assert_eq!(unmet_accepted(&record, &state), Vec::<String>::new());
    state.overridden = true;
    assert_eq!(unmet_accepted(&record, &state), ["c1"]);
    record.criteria[1].status = CriterionStatus::Partial;
    assert_eq!(unmet_accepted(&record, &state), ["c1", "c2"]);
}

#[test]
fn instruction_files_sort_by_repository_then_path_and_flag_several_repositories() {
    let row = |repo: &str, path: &str| FileRow {
        repo: repo.to_owned(),
        path: path.to_owned(),
        lines: 10,
        chars: 100,
    };
    let rows = [
        row("b/app", "CLAUDE.md"),
        row("a/app", "docs/x.md"),
        row("a/app", "AGENTS.md"),
    ];
    let view = instruction_files_view(Executor::Session, true, &rows);
    let order: Vec<(&str, &str)> = view
        .files
        .iter()
        .map(|file| (file.repo.as_str(), file.path.as_str()))
        .collect();
    assert_eq!(
        order,
        [
            ("a/app", "AGENTS.md"),
            ("a/app", "docs/x.md"),
            ("b/app", "CLAUDE.md")
        ]
    );
    assert!(view.multi_repo);
    assert_eq!(view.files[0].reach, Reach::Handed);
    assert_eq!(view.files[2].reach, Reach::Session);
    assert!(!instruction_files_view(Executor::Runner, true, &rows[1..]).multi_repo);
}
