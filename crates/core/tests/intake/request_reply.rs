use bauherr_core::requests::{DraftData, RequestError, context_of, parse_reply};
use serde_json::Value;

use crate::support::{replay, to_json, vectors};

const DID_NOT_ANSWER: &str = "The model did not answer with JSON.";

#[test]
fn reads_the_reply_of_the_model_like_the_typescript() {
    for row in vectors("request_reply") {
        let raw = row["args"][0].as_str().unwrap();
        let got = parse_reply(raw);
        match (row.get("out"), row["error"].as_str()) {
            (Some(want), _) => assert_eq!(to_json(&got.unwrap()), *want, "{raw}"),
            (None, Some(DID_NOT_ANSWER)) => {
                assert_eq!(
                    got,
                    Err(RequestError::Invalid(DID_NOT_ANSWER.to_owned())),
                    "{raw}"
                );
            }
            (None, Some(_)) => {
                let RequestError::Invalid(message) = got.unwrap_err() else {
                    panic!("{raw}")
                };
                assert!(
                    message.starts_with("The model's reply does not fit: "),
                    "{raw}"
                );
            }
            (None, None) => panic!("{row}"),
        }
    }
}

#[test]
fn explains_a_reply_that_does_not_fit_with_the_first_problem() {
    for (raw, want) in [
        (
            r#"{"reply":"x"}"#,
            "The model's reply does not fit: type: Invalid option: expected one of \"bug\"|\"change\"|\"question\"|\"chore\"",
        ),
        (
            r#"{"reply":" ","type":"bug"}"#,
            "The model's reply does not fit: reply: Too small: expected string to have >=1 characters",
        ),
        (
            r#"{"reply":"x","type":"bug","questions":[{"field":"a","text":"t","options":["a"],"suggested":"a"}]}"#,
            "The model's reply does not fit: questions.0.options: Too small: expected array to have >=2 items",
        ),
    ] {
        assert_eq!(
            parse_reply(raw).unwrap_err(),
            RequestError::Invalid(want.to_owned()),
            "{raw}"
        );
    }
}

#[test]
fn writes_the_draft_for_the_model_like_the_typescript() {
    replay("request_context", |row| {
        let data: DraftData = serde_json::from_value(row["args"][0].clone()).unwrap();
        Value::String(context_of(&data))
    });
}
