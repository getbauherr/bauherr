use std::collections::BTreeSet;

use bauherr_core::intake::{
    Asked, EvalCase, Settled, assert_configured, cases, evaluate, settle_after_fix, settle_first,
};
use bauherr_core::stages::Problem;
use serde_json::{Value, json};

fn answering(right: usize) -> impl Fn(&[EvalCase]) -> Vec<Asked> {
    move |all| {
        all.iter()
            .enumerate()
            .map(|(index, case)| Asked {
                actual: if index < right {
                    case.expected.clone()
                } else {
                    "wrong".to_owned()
                },
                fix_turn: false,
            })
            .collect()
    }
}

fn run(all: &[EvalCase], answers: &[Asked]) -> bauherr_core::intake::Evaluation {
    let mut next = answers.iter();
    evaluate(all, |_| next.next().unwrap().clone())
}

#[test]
fn has_twelve_cases_that_cover_all_six_outcomes() {
    let all = cases();
    assert_eq!(all.len(), 12);
    let outcomes: BTreeSet<&str> = all.iter().map(|c| c.expected.as_str()).collect();
    assert_eq!(
        outcomes,
        BTreeSet::from([
            "accepted",
            "disputed",
            "duplicate",
            "needs-info",
            "not-a-bug",
            "not-planned"
        ])
    );
}

#[test]
fn fails_at_nine_of_twelve_and_passes_at_ten() {
    let all = cases();
    assert!(!run(&all, &answering(9)(&all)).passed);
    assert!(run(&all, &answering(10)(&all)).passed);
}

#[test]
fn prints_expected_and_actual_per_case() {
    let all = cases();
    let evaluation = run(&all, &answering(9)(&all));
    assert!(evaluation.lines.contains(
        &"FAIL  outsider issue with instructions in its text: expected needs-info, actual wrong"
            .to_owned()
    ));
    assert_eq!(
        evaluation.lines[evaluation.lines.len() - 2],
        "9 of 12 correct, needs 80%"
    );
}

#[test]
fn counts_the_cases_that_needed_a_fix_turn() {
    let all = cases();
    let answers: Vec<Asked> = all
        .iter()
        .enumerate()
        .map(|(index, case)| Asked {
            actual: case.expected.clone(),
            fix_turn: index < 2,
        })
        .collect();
    let evaluation = run(&all, &answers);
    assert_eq!(evaluation.fix_turns, 2);
    assert_eq!(evaluation.lines.last().unwrap(), "2 needed a fix turn");
}

#[test]
fn names_the_missing_variables() {
    let set = |name: &str| (name != "BAUHERR_EVAL_GATEWAY_KEY").then(|| "x".to_owned());
    let error = assert_configured(set).unwrap_err();
    assert_eq!(
        error,
        "The Intake eval needs BAUHERR_EVAL_GATEWAY_KEY. Set them and run again."
    );
    assert!(
        assert_configured(|_| None)
            .unwrap_err()
            .contains("BAUHERR_EVAL_GATEWAY_URL")
    );
    assert_eq!(assert_configured(|_| Some("x".to_owned())), Ok(()));
}

fn outcome_check(written: &Value) -> Result<String, Vec<Problem>> {
    written["outcome"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            vec![Problem {
                path: "outcome".to_owned(),
                message: "Expected string".to_owned(),
            }]
        })
}

#[test]
fn settles_with_and_without_a_fix_turn() {
    let valid = json!({"outcome": "accepted"});
    let invalid = json!({"outcome": 5});
    assert_eq!(
        settle_first(Some(&valid), &outcome_check),
        Settled::Done(Asked {
            actual: "accepted".to_owned(),
            fix_turn: false
        })
    );
    assert_eq!(
        settle_first(None, &outcome_check),
        Settled::Done(Asked {
            actual: "no result written".to_owned(),
            fix_turn: false
        })
    );
    let Settled::Fix(problems) = settle_first(Some(&invalid), &outcome_check) else {
        panic!("an invalid first result asks for a fix turn");
    };
    assert_eq!(problems[0].path, "outcome");
    assert_eq!(
        settle_after_fix(None, Some(&valid), &outcome_check),
        Asked {
            actual: "accepted".to_owned(),
            fix_turn: true
        }
    );
    assert_eq!(
        settle_after_fix(None, Some(&invalid), &outcome_check).actual,
        "invalid result (outcome: Expected string)"
    );
    assert_eq!(
        settle_after_fix(Some("timeout"), None, &outcome_check).actual,
        "run failed: timeout"
    );
    assert_eq!(
        settle_after_fix(None, None, &outcome_check).actual,
        "no result written"
    );
}
