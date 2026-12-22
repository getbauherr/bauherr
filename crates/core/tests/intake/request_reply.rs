use bauherr_core::requests::{
    CLOSED_TURN, DraftData, NOT_THE_REQUESTS_CONVERSATION, RequestError, comments_title,
    context_of, empty_draft, parse_reply, system_of,
};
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

/// The `fields` of the vectors are in the order the database stores them (jsonb: shorter keys first), which is how
/// the TypeScript read the draft back before it wrote it for the model.
#[test]
fn writes_the_draft_for_the_model_like_the_typescript() {
    replay("request_context", |row| {
        let data: DraftData = serde_json::from_value(row["args"][0].clone()).unwrap();
        Value::String(context_of(&data))
    });
}

#[test]
fn words_the_pinned_sentences_of_the_request_chat() {
    let system = system_of("SKILL", &empty_draft());
    assert!(system.starts_with("SKILL\n\n## The draft now\n\n{\"type\":null,"));
    assert_eq!(comments_title(42), "Request 42 comments");
    assert_eq!(CLOSED_TURN, "This request is closed: start a new one.");
    assert_eq!(
        NOT_THE_REQUESTS_CONVERSATION,
        "This conversation does not belong to the request."
    );
}
