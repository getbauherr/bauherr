use bauherr_core::events::{AppEvent, EventType, Stage};
use bauherr_core::views::failures::{FailureView, failure_summary, failures_of, plain_reason};
use bauherr_core::views::instruction_files::{Executor, Reach, Warning, reach_of, warnings_of};
use bauherr_core::views::positions::{FINDING_CAP, HANDOFF_CAP};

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

#[test]
fn position_caps_are_the_documented_ones() {
    assert_eq!((FINDING_CAP, HANDOFF_CAP), (300, 600));
    let _ = EventType::WORDS.len();
}
