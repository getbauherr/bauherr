use bauherr_core::runs::steps::{
    CheckStatus, PlanState, StepInput, StepKind, StepStatus, StoredStep, plan_progress,
    read_checks, read_step, step_of,
};
use serde_json::json;

fn stored(plan_step: Option<i64>) -> StoredStep {
    StoredStep {
        at: "t".to_owned(),
        text: "x".to_owned(),
        kind: None,
        plan_step,
        output: None,
        status: None,
        files: None,
    }
}

#[test]
fn a_plain_sentence_is_a_step_without_a_kind() {
    let input = read_step(&json!("Read the list")).unwrap();
    assert_eq!(input, StepInput::Text("Read the list".to_owned()));
    let step = step_of(input, "2026-11-01T00:00:00.000Z");
    assert_eq!((step.text.as_str(), step.kind), ("Read the list", None));
}

#[test]
fn a_typed_step_defaults_to_a_note_and_keeps_the_last_4096_units_of_output() {
    let output = format!("{}{}", "a".repeat(5000), "tail");
    let input = read_step(&json!({ "text": "ran", "kind": "command", "output": output, "status": "done", "files": ["a.ts"], "planStep": 2 })).unwrap();
    let step = step_of(input, "t");
    assert_eq!(
        (step.kind, step.status, step.plan_step),
        (Some(StepKind::Command), Some(StepStatus::Done), Some(2))
    );
    let kept = step.output.unwrap();
    assert_eq!(kept.chars().count(), 4096);
    assert!(kept.ends_with("tail"));
    let note = step_of(read_step(&json!({ "text": "n" })).unwrap(), "t");
    assert_eq!(note.kind, Some(StepKind::Note));
}

#[test]
fn bad_steps_are_refused() {
    let bad = [
        json!(""),
        json!("x".repeat(501)),
        json!({ "text": "a", "extra": 1 }),
        json!({ "text": "a", "kind": "dance" }),
        json!({}),
        json!(7),
    ];
    for value in bad {
        assert!(read_step(&value).is_err(), "{value}");
    }
}

#[test]
fn criteria_checks_read_met_and_open_up_to_seven() {
    let checks =
        read_checks(&json!([{ "id": "c1", "status": "met" }, { "id": "c2", "status": "open" }]))
            .unwrap();
    assert_eq!(checks.get("c1"), Some(&CheckStatus::Met));
    let many: Vec<_> = (1..=8)
        .map(|n| json!({ "id": format!("c{n}"), "status": "met" }))
        .collect();
    assert!(read_checks(&json!(many)).is_err());
    assert!(read_checks(&json!(many[..7])).is_ok());
    assert!(read_checks(&json!([{ "id": "c1", "status": "maybe" }])).is_err());
    assert!(read_checks(&json!([{ "id": "x1", "status": "met" }])).is_err());
}

#[test]
fn plan_steps_before_the_reached_one_are_done_and_a_finished_run_has_all_done() {
    let plan: Vec<String> = ["a", "b", "c"].map(str::to_owned).to_vec();
    let states = |finished, steps: &[StoredStep]| -> Vec<PlanState> {
        plan_progress(&plan, steps, finished)
            .into_iter()
            .map(|view| view.state)
            .collect()
    };
    assert_eq!(states(false, &[]), [PlanState::Open; 3]);
    assert_eq!(
        states(false, &[stored(Some(2)), stored(None)]),
        [PlanState::Done, PlanState::Current, PlanState::Open]
    );
    assert_eq!(states(true, &[stored(Some(1))]), [PlanState::Done; 3]);
}
