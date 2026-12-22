use bauherr_core::events::{AppEvent, CommentRole};
use bauherr_core::intake::StoredEvent;
use bauherr_core::record::schema::RecordType;
use bauherr_core::requests::{
    Asked, CommentFileRow, CommentFileView, DraftData, DraftFile, DraftState, FIELDS,
    MAX_QUESTIONS_PER_ROUND, MAX_ROUNDS, ModelReply, OUT_OF_QUESTIONS, RequestError,
    RequestQuestion, Similar, SimilarItem, accept_round, apply, check_comment, checked,
    comment_actor, comment_file_url, comments_of, delivered_event, draft_view, empty_draft,
    field_keys, offer, offer_text, offers_similar, problem_first, problem_question, readiness,
    similar_open, still_missing, turn_content, unseen_comments,
};
use chrono::TimeDelta;
use serde_json::{Value, json};

use crate::support::{at, replay, thrown, to_json};

fn kind(word: &str) -> RecordType {
    RecordType::from_word(word).unwrap()
}

fn fields_of(raw: &Value) -> bauherr_core::requests::Fields {
    raw.as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect()
}

fn questions_of(raw: &Value) -> Vec<RequestQuestion> {
    serde_json::from_value(raw.clone()).unwrap()
}

fn ask(field: &str, suggested: &str) -> RequestQuestion {
    RequestQuestion {
        field: field.to_owned(),
        text: format!("{field}?"),
        options: vec!["a".to_owned(), "b".to_owned()],
        suggested: suggested.to_owned(),
    }
}

#[test]
fn names_what_is_missing_like_the_typescript() {
    replay("readiness", |row| {
        let args = row["args"].as_array().unwrap();
        to_json(&readiness(
            kind(args[0].as_str().unwrap()),
            &fields_of(&args[1]),
        ))
    });
}

#[test]
fn lists_the_fields_of_each_type_in_order() {
    assert_eq!(FIELDS.len(), 4);
    assert_eq!(
        field_keys(RecordType::Bug),
        ["happened", "expected", "steps", "where", "frequency"]
    );
    assert_eq!(
        field_keys(RecordType::Change),
        ["who", "problem", "acceptance"]
    );
    assert_eq!(field_keys(RecordType::Question), ["question"]);
    assert_eq!(field_keys(RecordType::Chore), ["what", "where"]);
}

#[test]
fn checks_the_rounds_like_the_typescript() {
    replay("accept_round", |row| {
        let args = row["args"].as_array().unwrap();
        match accept_round(args[0].as_i64().unwrap(), &questions_of(&args[1])) {
            Ok(()) => json!(args[1]),
            Err(error) => thrown(&error),
        }
    });
}

#[test]
fn asks_the_problem_first_like_the_typescript() {
    replay("problem_first", |row| {
        let args = row["args"].as_array().unwrap();
        to_json(&problem_first(
            kind(args[0].as_str().unwrap()),
            &fields_of(&args[1]),
            args[2].as_i64().unwrap(),
            questions_of(&args[3]),
        ))
    });
    assert_eq!(problem_question().field, "problem");
}

#[test]
fn keeps_only_the_questions_of_fields_that_are_still_open() {
    replay("still_missing", |row| {
        let args = row["args"].as_array().unwrap();
        to_json(&still_missing(
            kind(args[0].as_str().unwrap()),
            &fields_of(&args[1]),
            &questions_of(&args[2]),
        ))
    });
}

#[test]
fn allows_three_questions_in_each_of_two_rounds() {
    assert_eq!((MAX_QUESTIONS_PER_ROUND, MAX_ROUNDS), (3, 2));
    assert!(accept_round(0, &[ask("a", "a"), ask("b", "a"), ask("c", "a")]).is_ok());
    assert!(accept_round(1, &[ask("a", "a")]).is_ok());
    assert!(matches!(
        accept_round(
            0,
            &[ask("a", "a"), ask("b", "a"), ask("c", "a"), ask("d", "a")]
        ),
        Err(RequestError::QuestionsRefused(_))
    ));
    assert!(matches!(
        accept_round(2, &[ask("a", "a")]),
        Err(RequestError::QuestionsRefused(_))
    ));
    assert!(matches!(
        accept_round(0, &[ask("a", "z")]),
        Err(RequestError::QuestionsRefused(_))
    ));
}

fn reply(extra: &Value) -> ModelReply {
    let mut body = json!({ "reply": "Thanks.", "type": "bug" });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    bauherr_core::requests::parse_reply(&body.to_string()).unwrap()
}

fn draft(rounds: i64) -> DraftData {
    DraftData {
        rounds,
        ..empty_draft()
    }
}

#[test]
fn takes_questions_after_the_rounds_as_refused_and_not_as_an_error() {
    let asking = reply(
        &json!({ "questions": [{ "field": "a", "text": "t", "options": ["a", "b"], "suggested": "a" }] }),
    );
    assert_eq!(
        checked(2, asking.clone()),
        Ok(Asked {
            reply: asking.clone(),
            refused: true
        })
    );
    assert_eq!(
        checked(1, asking.clone()),
        Ok(Asked {
            reply: asking,
            refused: false
        })
    );
    let bad = reply(
        &json!({ "questions": [{ "field": "a", "text": "t", "options": ["a", "b"], "suggested": "z" }] }),
    );
    assert!(matches!(
        checked(0, bad),
        Err(RequestError::QuestionsRefused(_))
    ));
}

#[test]
fn merges_the_fields_and_counts_a_round_once_per_turn() {
    let given = reply(&json!({
        "title": "Export stops", "summary": "It stops.",
        "fields": { "happened": " It stops ", "where": "", "nonsense": "x" },
        "questions": [
            { "field": "expected", "text": "e?", "options": ["a", "b"], "suggested": "a" },
            { "field": "happened", "text": "h?", "options": ["a", "b"], "suggested": "a" },
            { "field": "nope", "text": "n?", "options": ["a", "b"], "suggested": "a" },
        ],
    }));
    let (next, message) = apply(&draft(0), &given, false);
    assert_eq!(next.kind, Some(RecordType::Bug));
    assert_eq!(to_json(&next.fields), json!({ "happened": "It stops" }));
    assert_eq!(
        next.questions
            .iter()
            .map(|q| q.field.as_str())
            .collect::<Vec<_>>(),
        ["expected"]
    );
    assert_eq!(
        (next.rounds, next.title.as_str(), next.summary.as_str()),
        (1, "Export stops", "It stops.")
    );
    assert_eq!(message, "Thanks.");
    assert!(next.answer.is_none());
}

#[test]
fn keeps_a_type_the_owner_confirmed_and_says_when_the_model_changed_its_mind() {
    let mut confirmed = draft(0);
    confirmed.kind = Some(RecordType::Change);
    confirmed.type_confirmed = true;
    let (next, message) = apply(
        &confirmed,
        &reply(&json!({ "confirm": "This is a bug." })),
        false,
    );
    assert_eq!(
        (next.kind, message.as_str()),
        (Some(RecordType::Change), "Thanks.")
    );
    let (first, message) = apply(
        &draft(0),
        &reply(&json!({ "confirm": "This is a bug." })),
        false,
    );
    assert_eq!(
        (first.kind, message.as_str()),
        (Some(RecordType::Bug), "This is a bug.\n\nThanks.")
    );
    let mut typed = draft(0);
    typed.kind = Some(RecordType::Bug);
    assert_eq!(
        apply(&typed, &reply(&json!({ "confirm": "x" })), false).1,
        "Thanks."
    );
}

#[test]
fn says_so_when_the_rounds_are_used_up_and_fields_are_still_missing() {
    let asking = reply(
        &json!({ "questions": [{ "field": "happened", "text": "t", "options": ["a", "b"], "suggested": "a" }] }),
    );
    let (next, message) = apply(&draft(2), &asking, true);
    assert!(next.questions.is_empty());
    assert_eq!(next.rounds, 2);
    assert_eq!(message, format!("Thanks.{OUT_OF_QUESTIONS}"));
    let complete = reply(
        &json!({ "fields": { "happened": "a", "expected": "b", "steps": "c", "where": "d", "frequency": "e" } }),
    );
    assert_eq!(apply(&draft(2), &complete, true).1, "Thanks.");
}

#[test]
fn puts_the_problem_first_for_a_change_and_keeps_the_old_title_without_a_new_one() {
    let asking = reply(
        &json!({ "type": "change", "questions": [{ "field": "who", "text": "w?", "options": ["a", "b"], "suggested": "a" }] }),
    );
    let mut before = draft(0);
    before.title = "Old".to_owned();
    let (next, _) = apply(&before, &asking, false);
    assert_eq!(
        next.questions
            .iter()
            .map(|q| q.field.as_str())
            .collect::<Vec<_>>(),
        ["problem", "who"]
    );
    assert_eq!(next.title, "Old");
}

#[test]
fn answers_a_question_in_the_chat_and_stores_the_answer() {
    let question = reply(&json!({ "type": "question", "answer": "On Monday." }));
    assert_eq!(
        apply(&draft(0), &question, false).0.answer.as_deref(),
        Some("On Monday.")
    );
    let plain = reply(&json!({ "type": "question" }));
    assert_eq!(
        apply(&draft(0), &plain, false).0.answer.as_deref(),
        Some("Thanks.")
    );
}

#[test]
fn offers_a_similar_request_on_the_first_turn_only() {
    assert!(offers_similar(&draft(0)));
    assert!(!offers_similar(&draft(1)));
    assert!(!offers_similar(&DraftData {
        offered: true,
        ..draft(0)
    }));
    let similar = Similar {
        number: 4,
        title: "Export stops".to_owned(),
        url: "https://x/4".to_owned(),
    };
    let offered = offer(
        &DraftData {
            questions: vec![ask("a", "a")],
            ..draft(0)
        },
        Some(similar.clone()),
    );
    assert!(offered.offered && offered.questions.is_empty());
    assert_eq!(offered.offer, Some(similar.clone()));
    assert_eq!(
        offer_text(&similar),
        "This looks like the open request \"Export stops\" (#4). Do you want to join it instead of sending a new request? Say what you need if it is different."
    );
    assert_eq!(offer(&draft(0), None).offer, None);
}

#[test]
fn names_attached_files_for_the_model() {
    assert_eq!(turn_content("hello", &[]), "hello");
    assert_eq!(
        turn_content("hello", &["a.png".to_owned(), "b.pdf".to_owned()]),
        "hello\n[attached: a.png, b.pdf]"
    );
}

fn open(number: i64, title: &str) -> SimilarItem {
    SimilarItem {
        number,
        title: title.to_owned(),
        url: Some(format!("https://x/{number}")),
    }
}

#[test]
fn finds_the_open_issue_that_shares_most_of_its_words() {
    let text = "The export of the monthly report stops with an error when the file is large";
    let items = [
        open(1, "Export of the monthly report stops today"),
        open(2, "Monthly report export stops with an error"),
        open(3, "Dark mode please"),
        SimilarItem {
            url: None,
            ..open(4, "Export monthly report stops error large file")
        },
    ];
    let found = similar_open(text, &items).unwrap();
    assert_eq!((found.number, found.url.as_str()), (2, "https://x/2"));
    assert_eq!(similar_open(text, &items[2..3]), None);
    assert_eq!(similar_open("Something else entirely", &items), None);
    assert_eq!(similar_open(text, &[]), None);
    assert_eq!(similar_open(text, &items[3..]).unwrap().url, "");
}

#[test]
fn needs_three_shared_words_and_sixty_percent_of_the_title() {
    let two = [open(1, "Export report stops")];
    assert_eq!(similar_open("export report", &two), None);
    let long = [open(1, "export report stops working again today")];
    assert_eq!(similar_open("export report stops", &long), None);
    let fits = [open(1, "export report stops working")];
    assert!(similar_open("export report stops", &fits).is_some());
    let exactly = [open(1, "export report stops working today")];
    assert!(similar_open("export report stops", &exactly).is_some());
    let short = [open(1, "Der Bericht über Müll stoppt")];
    assert!(similar_open("bericht über müll stoppt immer", &short).is_some());
}

fn event(id: i64, minutes: i64, event: AppEvent) -> StoredEvent {
    StoredEvent {
        id,
        created_at: at("2026-11-19T10:00:00Z") + TimeDelta::minutes(minutes),
        event,
    }
}

fn commented(message_id: i64, role: CommentRole, text: &str) -> AppEvent {
    AppEvent::RequestCommented {
        message_id,
        author: "a@b.c".to_owned(),
        role,
        text: text.to_owned(),
        files: 1,
    }
}

fn file(id: i64, message: i64) -> CommentFileRow {
    CommentFileRow {
        message_id: message,
        file: CommentFileView {
            id,
            conversation_id: 9,
            name: format!("f{id}.png"),
            content_type: "image/png".to_owned(),
        },
    }
}

#[test]
fn hands_each_comment_over_exactly_once() {
    let files = [file(1, 100), file(2, 101), file(3, 100)];
    let mut log = vec![
        event(1, 0, AppEvent::IntakeAccepted {}),
        event(2, 1, commented(100, CommentRole::Bauherr, "first")),
        event(3, 2, commented(101, CommentRole::ProductOwner, "second")),
    ];
    let unseen = unseen_comments(&log, &files);
    assert_eq!(
        unseen.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(
        unseen[0].files.iter().map(|f| f.id).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(
        comment_file_url(&unseen[0].files[0]),
        "/api/conversations/9/files/1"
    );
    let delivered = delivered_event("42", &unseen).unwrap();
    assert_eq!(
        delivered,
        AppEvent::RunCommentsDelivered {
            run_id: "42".to_owned(),
            through: 3,
            count: 2
        }
    );
    log.push(event(4, 3, delivered));
    assert!(unseen_comments(&log, &files).is_empty());
    log.push(event(5, 4, commented(102, CommentRole::Bauherr, "third")));
    let later = unseen_comments(&log, &files);
    assert_eq!(later.iter().map(|c| c.id).collect::<Vec<_>>(), [5]);
    assert_eq!(comments_of(&log, &files).len(), 3);
    assert_eq!(delivered_event("43", &[]), None);
    assert_eq!(to_json(&later[0])["at"], "2026-11-19T10:04:00.000Z");
}

#[test]
fn refuses_more_than_ten_files_and_counts_each_file_once() {
    assert_eq!(check_comment(&[1, 1, 2]), Ok(2));
    assert_eq!(check_comment(&[]), Ok(0));
    assert_eq!(check_comment(&(1..=10).collect::<Vec<_>>()), Ok(10));
    assert_eq!(
        check_comment(&(1..=11).collect::<Vec<_>>()).unwrap_err().0,
        "Too many files in one comment."
    );
    assert_eq!(
        format!("{:?}", comment_actor(CommentRole::Bauherr)),
        "Owner"
    );
    assert_eq!(
        format!("{:?}", comment_actor(CommentRole::ProductOwner)),
        "Reporter"
    );
}

#[test]
fn shows_the_draft_as_the_page_needs_it() {
    let mut data = draft(1);
    data.kind = Some(RecordType::Change);
    data.title = "Faster export".to_owned();
    data.fields.insert("who".to_owned(), "admins".to_owned());
    let files = vec![DraftFile {
        id: 1,
        name: "a.png".to_owned(),
        content_type: "image/png".to_owned(),
        bytes: 5,
    }];
    let view = to_json(&draft_view(DraftState::Open, &data, files, Some(12)));
    assert_eq!(view["typeWord"], "Something new or different (change)");
    assert_eq!(
        view["missing"],
        json!([
            "What they are trying to get done, and what is in the way",
            "How they will know it works"
        ])
    );
    assert_eq!(view["complete"], false);
    assert_eq!(
        view["fields"][0],
        json!({ "key": "who", "label": "Who needs it", "value": "admins" })
    );
    assert_eq!(
        (
            view["issueNumber"].clone(),
            view["rounds"].clone(),
            view["state"].clone()
        ),
        (json!(12), json!(1), json!("open"))
    );
    let blank = to_json(&draft_view(
        DraftState::Closed,
        &empty_draft(),
        Vec::new(),
        None,
    ));
    assert_eq!(
        (
            blank["type"].clone(),
            blank["typeWord"].clone(),
            blank["fields"].clone(),
            blank["complete"].clone()
        ),
        (Value::Null, json!(""), json!([]), json!(false))
    );
}
