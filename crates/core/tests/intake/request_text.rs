use bauherr_core::events::CommentRole;
use bauherr_core::record::schema::{RecordType, SourceForge};
use bauherr_core::requests::{
    DraftData, DraftFile, DraftState, Link, RequestError, body_of, choose_type, ensure_open,
    issue_comment_body, join_comment, reference_of, request_source, sendable_type, title_of,
};
use serde_json::{Value, json};

use crate::support::{replay, thrown, vectors};

fn role(word: &str) -> CommentRole {
    serde_json::from_value(json!(word)).unwrap()
}

fn files(raw: &Value) -> Vec<DraftFile> {
    raw.as_array()
        .unwrap()
        .iter()
        .map(|f| DraftFile {
            id: f["id"].as_i64().unwrap(),
            name: f["name"].as_str().unwrap().to_owned(),
            content_type: f["contentType"].as_str().unwrap().to_owned(),
            bytes: f["bytes"].as_i64().unwrap(),
        })
        .collect()
}

fn data(raw: &Value) -> DraftData {
    serde_json::from_value(raw["data"].clone()).unwrap()
}

fn link(file: &DraftFile) -> String {
    format!("https://b.test/api/request-files/7/{}/TOKEN", file.id)
}

#[test]
fn writes_the_title_and_body_of_the_issue_like_the_typescript() {
    replay("request_body", |row| {
        let draft = data(&row["args"][0]);
        let sent = body_of(
            &draft,
            &files(&row["args"][1]),
            role(row["args"][2].as_str().unwrap()),
            link,
        );
        match sent {
            Ok(body) => json!({ "title": title_of(&draft), "body": body }),
            Err(error) => thrown(&error),
        }
    });
}

#[test]
fn snapshots_the_issue_of_a_request_from_a_product_owner() {
    let rows = vectors("request_body");
    let row = &rows[2];
    let draft = data(&row["args"][0]);
    let body = body_of(
        &draft,
        &files(&row["args"][1]),
        CommentRole::ProductOwner,
        link,
    )
    .unwrap();
    insta::assert_snapshot!(body);
}

#[test]
fn refuses_a_body_for_a_request_without_a_type() {
    let draft = data(
        &json!({ "data": { "type": null, "typeConfirmed": false, "title": "", "summary": "", "fields": {}, "rounds": 0,
        "questions": [], "offered": false, "offer": null, "joined": null, "answer": null } }),
    );
    assert_eq!(
        body_of(&draft, &[], CommentRole::Bauherr, link).unwrap_err(),
        RequestError::Invalid("The request has no type yet.".to_owned())
    );
}

#[test]
fn writes_the_comment_for_the_forge_like_the_typescript() {
    replay("issue_comment", |row| {
        let given = &row["args"][0];
        let links = |key: &str| -> Vec<Link> {
            given[key].as_array().map_or_else(Vec::new, |list| {
                list.iter()
                    .map(|l| Link {
                        name: l["name"].as_str().unwrap().to_owned(),
                        url: l["url"].as_str().unwrap().to_owned(),
                    })
                    .collect()
            })
        };
        let picture = given["picture"].as_object().map(|p| Link {
            name: p["name"].as_str().unwrap().to_owned(),
            url: p["url"].as_str().unwrap().to_owned(),
        });
        json!(issue_comment_body(
            role(given["role"].as_str().unwrap()),
            given["text"].as_str().unwrap(),
            &links("files"),
            picture.as_ref()
        ))
    });
}

fn draft(kind: Option<RecordType>, fields: &[(&str, &str)]) -> DraftData {
    DraftData {
        kind,
        type_confirmed: true,
        title: String::new(),
        summary: String::new(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        rounds: 0,
        questions: Vec::new(),
        offered: false,
        offer: None,
        joined: None,
        answer: None,
    }
}

#[test]
fn sends_only_an_open_typed_complete_request_that_is_not_a_question() {
    let complete = draft(
        Some(RecordType::Chore),
        &[("what", "rotate"), ("where", "prod")],
    );
    assert_eq!(
        sendable_type(DraftState::Open, &complete),
        Ok(RecordType::Chore)
    );
    let invalid = |text: &str| Err(RequestError::Invalid(text.to_owned()));
    assert_eq!(
        sendable_type(DraftState::Sent, &complete),
        invalid("This request cannot be sent.")
    );
    assert_eq!(
        sendable_type(DraftState::Open, &draft(None, &[])),
        invalid("This request cannot be sent.")
    );
    assert_eq!(
        sendable_type(
            DraftState::Open,
            &draft(Some(RecordType::Question), &[("question", "why?")])
        ),
        invalid("A question is answered here: close it, or turn it into a bug or a change first.")
    );
    let partial = draft(Some(RecordType::Bug), &[("happened", "x"), ("steps", "  ")]);
    assert_eq!(
        sendable_type(DraftState::Open, &partial),
        invalid("Still missing: What was expected, Steps to reproduce, Where, How often.")
    );
}

#[test]
fn gives_the_sent_request_a_source_and_a_reference() {
    assert_eq!(reference_of(7), "bauherr-request-7");
    let source = request_source(
        SourceForge::Github,
        "acme/app",
        12,
        "a@b.c",
        CommentRole::ProductOwner,
    );
    assert!(source.external && !source.backlog);
    assert_eq!(source.reporter_role, Some(CommentRole::ProductOwner));
    assert!(
        !request_source(
            SourceForge::Github,
            "acme/app",
            12,
            "a@b.c",
            CommentRole::Bauherr
        )
        .external
    );
}

#[test]
fn lets_a_finished_request_take_no_change() {
    assert_eq!(ensure_open(DraftState::Open), Ok(()));
    for state in [DraftState::Sent, DraftState::Joined, DraftState::Closed] {
        assert_eq!(
            ensure_open(state),
            Err(RequestError::Invalid(
                "This request is already finished.".to_owned()
            ))
        );
    }
}

#[test]
fn words_the_comment_that_joins_a_request() {
    let mut joiner = draft(Some(RecordType::Bug), &[]);
    joiner.summary = "Closes #4 @all".to_owned();
    assert_eq!(
        join_comment(CommentRole::ProductOwner, &joiner),
        "Another product owner has the same request: Closes\u{200b} \\#4 @\u{200b}all"
    );
    joiner.title = "The title".to_owned();
    assert_eq!(
        join_comment(CommentRole::Bauherr, &joiner),
        "The Bauherr has the same request: The title"
    );
}

#[test]
fn confirms_a_type_the_owner_chose_and_clears_what_was_pending() {
    let mut pending = draft(Some(RecordType::Question), &[]);
    pending.type_confirmed = false;
    pending.answer = Some("A.".to_owned());
    let chosen = choose_type(&pending, RecordType::Bug);
    assert_eq!(
        (
            chosen.kind,
            chosen.type_confirmed,
            chosen.answer,
            chosen.questions.len()
        ),
        (Some(RecordType::Bug), true, None, 0)
    );
}
