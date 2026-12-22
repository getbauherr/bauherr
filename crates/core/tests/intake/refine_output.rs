use bauherr_core::refine::parse_refine;
use serde_json::json;

use crate::support::{replay, thrown, to_json};

#[test]
fn reads_the_answer_of_the_model_like_the_typescript() {
    replay("refine_output", |row| {
        let raw = row["args"][0].as_str().unwrap();
        parse_refine(raw).map_or_else(|error| thrown(&error), |out| to_json(&out))
    });
}

#[test]
fn accepts_a_question_with_a_patch_and_fills_the_defaults() {
    let raw = json!({
        "reply": "Changed C2.", "status": "ask", "patch": { "goal": "New goal." },
        "next": { "ref": "risk", "why": "w", "question": "Ship?", "options": [{ "label": "Yes" }, { "label": "No" }], "recommended": 2 },
    });
    let out = parse_refine(&raw.to_string()).unwrap();
    assert!(out.topics.is_empty() && out.refs.is_empty());
    assert_eq!(out.patch.goal.as_deref(), Some("New goal."));
    assert_eq!(out.next.unwrap().options.len(), 2);
}

#[test]
fn names_the_first_problem_and_where_it_is() {
    for (raw, want) in [
        (
            "I would ask about the rollout.",
            "The model did not answer with a JSON object.",
        ),
        ("{\"reply\": }", "The model answer is not valid JSON."),
        (
            r#"{"reply":1,"status":"done"}"#,
            "The model answer is invalid at reply: Invalid input: expected string, received number",
        ),
        (
            r#"{"reply":"x","status":"ask"}"#,
            "The model answer is invalid at next: status ask needs the next question",
        ),
        (
            r#"{"reply":"x","status":"done","refs":["everything"]}"#,
            "The model answer is invalid at refs.0: Invalid string: must match pattern /^(goal|risk|out|mockups|flow|c[1-9][0-9]*|step[1-7]|pin[1-9][0-9]*)$/",
        ),
    ] {
        assert_eq!(parse_refine(raw).unwrap_err().0, want);
    }
}
