#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod requests_support;
mod writer_support;

use bauherr_core::events::{AppEvent, CommentRole};
use bauherr_core::record::schema::RecordType;
use bauherr_core::requests::{DraftState, OUT_OF_QUESTIONS, RETRY_LINE, RequestError};
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_server::conversations::store::{NewFile, list_messages, store_file};
use bauherr_server::forge_io::writer::WriteError;
use bauherr_server::requests::{
    DraftChange, RequestsError, choose_type, close_request, join_existing, load_draft, save_draft,
    source_of,
};
use bauherr_server::secrets::file_token_fits;
use bauherr_server::state::{ChatRole, LlmError};
use bauherr_server::store::events::read_events;
use bauherr_server::store::records::read_record;
use bauherr_server::views::request_story::request_story;
use requests_support::{ORIGIN, Rig, ask, bug};
use serde_json::json;
use sqlx::PgPool;

const PNG: [u8; 12] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 1, 1, 1];

fn refusal(error: &RequestsError) -> &str {
    match error {
        RequestsError::Request(
            RequestError::Invalid(sentence) | RequestError::QuestionsRefused(sentence),
        ) => sentence,
        other => panic!("not a refusal of the request: {other:?}"),
    }
}

async fn record_count(rig: &Rig) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM records")
        .fetch_one(rig.pool())
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_complete_bug_needs_no_question_round_and_send_files_the_issue(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(
        id,
        "The export breaks for big cities. I press Export on the CO2 balance, every time.",
    )
    .await
    .unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.kind, Some(RecordType::Bug));
    assert!(view.complete && view.missing.is_empty() && view.questions.is_empty());
    assert_eq!(view.rounds, 0);
    let sent = rig.deliver(id, CommentRole::ProductOwner).await.unwrap();
    assert_eq!(rig.issues().len(), 1);
    assert_eq!(sent.issue_number, rig.issues()[0].number);
}

#[sqlx::test]
async fn the_turn_sends_the_skill_the_draft_and_the_chat_to_the_model(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    let calls = rig.bench.app.llm.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].workspace_id, rig.bench.world.workspace);
    assert!(
        calls[0]
            .system
            .starts_with("skill\n\n## The draft now\n\n{")
    );
    assert!(calls[0].system.contains("\"rounds\":0"));
    assert_eq!(calls[0].turns.len(), 1);
    assert_eq!(calls[0].turns[0].role, ChatRole::User);
    assert_eq!(calls[0].turns[0].content, "It breaks");
    let mut conn = rig.pool().acquire().await.unwrap();
    let messages = list_messages(&mut conn, id).await.unwrap();
    let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant"]);
    assert_eq!(messages[1].text, "Thank you.");
}

#[sqlx::test]
async fn a_change_that_arrives_as_a_solution_is_asked_for_its_problem_first(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&json!({
        "reply": "Thank you.", "type": "change", "title": "Add a button", "summary": "A button",
        "fields": {}, "questions": [ask("acceptance"), ask("who")]
    }));
    rig.say(id, "Add a button").await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.questions[0].field, "problem");
    assert_eq!(view.rounds, 1);
}

#[sqlx::test]
async fn no_third_round_is_asked_and_the_card_lists_what_is_missing(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    let again = json!({
        "reply": "More?", "type": "bug", "title": "t", "summary": "s",
        "fields": { "happened": "It stops" }, "questions": [ask("expected"), ask("steps")]
    });
    for text in ["It stops", "Some more", "And more"] {
        rig.model(&again);
        rig.say(id, text).await.unwrap();
        if text == "Some more" {
            let second = rig.view(id).await;
            assert_eq!(second.rounds, 2);
            assert!(
                second
                    .questions
                    .iter()
                    .all(|q| q.options.contains(&q.suggested))
            );
        }
    }
    let third = rig.view(id).await;
    assert_eq!(third.rounds, 2);
    assert!(third.questions.is_empty() && !third.complete);
    assert_eq!(
        third.missing,
        [
            "What was expected",
            "Steps to reproduce",
            "Where",
            "How often"
        ]
    );
    let mut conn = rig.pool().acquire().await.unwrap();
    let messages = list_messages(&mut conn, id).await.unwrap();
    assert_eq!(
        messages.last().unwrap().text,
        format!("More?{OUT_OF_QUESTIONS}")
    );
}

#[sqlx::test]
async fn four_questions_are_asked_again_once_and_then_refused(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    let questions = ["a", "b", "c", "d"].map(ask);
    let four = json!({
        "reply": "Thank you.", "type": "bug", "title": "t", "summary": "s", "fields": {},
        "questions": questions
    });
    rig.model(&four);
    rig.model(&four);
    let error = rig.say(id, "It stops").await.unwrap_err();
    assert!(refusal(&error).contains("at most 3 questions"), "{error}");
    let calls = rig.bench.app.llm.calls();
    assert_eq!(calls.len(), 2);
    let retry = &calls[1].turns;
    assert_eq!(retry.len(), 3);
    assert_eq!(retry[1].role, ChatRole::Assistant);
    assert_eq!(retry[2].content, RETRY_LINE);
}

#[sqlx::test]
async fn a_reply_that_is_no_json_is_asked_again_once(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.bench.app.llm.answer("Sorry, I cannot.");
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    assert_eq!(rig.bench.app.llm.calls().len(), 2);
    assert!(rig.view(id).await.complete);
}

#[sqlx::test]
async fn a_model_that_fails_keeps_the_message_and_the_draft(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.bench
        .app
        .llm
        .fail(LlmError::ModelUnavailable("down".to_owned()));
    let error = rig.say(id, "It breaks").await.unwrap_err();
    assert!(matches!(
        error,
        RequestsError::Model(LlmError::ModelUnavailable(_))
    ));
    let mut conn = rig.pool().acquire().await.unwrap();
    let messages = list_messages(&mut conn, id).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, "It breaks");
    let draft = load_draft(&mut conn, id).await.unwrap().unwrap();
    assert!(draft.data.offered && draft.data.questions.is_empty() && draft.data.kind.is_none());
}

#[sqlx::test]
async fn sending_twice_writes_one_issue_one_ticket_and_one_intake_event(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    let file = store_file(
        rig.pool(),
        &NewFile {
            workspace: rig.bench.world.workspace,
            conversation_id: id,
            name: "export-koeln.png",
            content_type: "image/png",
            bytes: &PNG,
        },
    )
    .await
    .unwrap();
    let first = rig.deliver(id, CommentRole::ProductOwner).await.unwrap();
    let second = rig.deliver(id, CommentRole::ProductOwner).await.unwrap();
    assert_eq!(second, first);
    let issues = rig.issues();
    assert_eq!(issues.len(), 1);
    let body = &issues[0].body;
    assert!(body.starts_with(DISCLOSURE));
    assert!(body.contains("Type: Something is broken (bug)"));
    assert!(body.contains("The export of the CO2 balance stops."));
    assert!(body.contains("Reference: bauherr-request-"));
    let prefix = format!(
        "![export-koeln.png]({ORIGIN}/api/request-files/{id}/{}/",
        file.id
    );
    let start = body.find(&prefix).expect("the file is linked") + prefix.len();
    let token = &body[start..body[start..].find(')').unwrap() + start];
    let keys = &rig.bench.app.state.keys;
    assert!(file_token_fits(keys, id, file.id, token));
    assert!(!file_token_fits(keys, id, file.id + 1, token));
    assert!(!body.contains("/api/conversations/"));
    assert_eq!(record_count(&rig).await, 1);
    let events = read_events(rig.pool(), first.record_id).await.unwrap();
    let accepted = events
        .iter()
        .filter(|stored| matches!(stored.event, AppEvent::IntakeAccepted {}))
        .count();
    assert_eq!(accepted, 1);
    assert_eq!(rig.view(id).await.state, DraftState::Sent);
    assert_eq!(rig.view(id).await.issue_number, Some(first.issue_number));
}

#[sqlx::test]
async fn two_sends_at_once_still_file_one_issue(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    let (a, b) = tokio::join!(
        rig.deliver(id, CommentRole::Bauherr),
        rig.deliver(id, CommentRole::Bauherr)
    );
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(rig.issues().len(), 1);
    assert_eq!(record_count(&rig).await, 1);
}

async fn author_is_named(pool: PgPool, role: CommentRole, line: &str, external: bool, by: &str) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    let sent = rig.deliver(id, role).await.unwrap();
    assert!(rig.issues().last().unwrap().body.contains(line));
    let stored = read_record(rig.pool(), sent.record_id).await.unwrap();
    let source = &stored.record.source;
    assert_eq!(source.reporter, "anna");
    assert_eq!(source.reporter_role, Some(role));
    assert_eq!(source.external, external);
    let mut conn = rig.pool().acquire().await.unwrap();
    let story = request_story(
        &mut conn,
        rig.bench.world.workspace,
        sent.record_id,
        rig.bench.app.state.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(story.events[0].who, by);
    assert_eq!(story.about.by, by);
}

#[sqlx::test]
async fn a_bauherr_is_named_as_the_author_in_issue_ticket_and_story(pool: PgPool) {
    let line = "Requested by the Bauherr in Bauherr.";
    author_is_named(pool, CommentRole::Bauherr, line, false, "anna (Bauherr)").await;
}

#[sqlx::test]
async fn a_product_owner_is_named_as_the_author_and_counts_as_outside(pool: PgPool) {
    let line = "Requested by a product owner in Bauherr.";
    let by = "anna (Product owner)";
    author_is_named(pool, CommentRole::ProductOwner, line, true, by).await;
}

#[sqlx::test]
async fn an_incomplete_draft_is_refused_with_what_is_missing(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    let mut partial = bug();
    partial["fields"] = json!({ "happened": "It stops" });
    rig.model(&partial);
    rig.say(id, "It stops").await.unwrap();
    let error = rig.deliver(id, CommentRole::Bauherr).await.unwrap_err();
    assert!(refusal(&error).starts_with("Still missing: What was expected"));
    assert!(rig.issues().is_empty());
    assert_eq!(record_count(&rig).await, 0);
}

#[sqlx::test]
async fn a_product_that_only_observes_files_no_issue_and_creates_no_ticket(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    rig.bench.set_product_state("observing").await;
    let error = rig.deliver(id, CommentRole::Bauherr).await.unwrap_err();
    assert!(matches!(error, RequestsError::Write(_)), "{error:?}");
    assert!(rig.issues().is_empty());
    assert_eq!(record_count(&rig).await, 0);
    assert_eq!(rig.view(id).await.state, DraftState::Open);
}

#[sqlx::test]
async fn a_product_without_a_repository_cannot_send(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    sqlx::query("DELETE FROM ticket_sources")
        .execute(rig.pool())
        .await
        .unwrap();
    let error = rig.deliver(id, CommentRole::Bauherr).await.unwrap_err();
    assert!(matches!(
        error,
        RequestsError::Write(WriteError::TargetNotFound(_))
    ));
    let mut conn = rig.pool().acquire().await.unwrap();
    let world = rig.bench.world;
    let error = source_of(&mut conn, world.workspace, world.product)
        .await
        .unwrap_err();
    assert_eq!(
        refusal(&error),
        "This product has no repository yet: connect one first."
    );
}

async fn open_issue_for(rig: &Rig, title: &str) -> i64 {
    rig.bench.issues(&[title]).await;
    rig.bench.sync().await;
    rig.issues()[0].number
}

#[sqlx::test]
async fn a_similar_open_request_is_offered_first_and_joining_files_no_issue(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let open = open_issue_for(&rig, "Invoice archive shows old totals after a refresh").await;
    let id = rig.draft().await;
    rig.say(id, "The invoice archive shows old totals after a refresh")
        .await
        .unwrap();
    assert!(rig.bench.app.llm.calls().is_empty());
    let offered = rig.view(id).await;
    assert_eq!(offered.offer.as_ref().map(|o| o.number), Some(open));
    join_existing(rig.pool(), &rig.bench.writer, id, CommentRole::ProductOwner)
        .await
        .unwrap();
    assert_eq!(rig.issues().len(), 1);
    let joined = rig.view(id).await;
    assert_eq!(joined.state, DraftState::Joined);
    assert_eq!(joined.joined.map(|j| j.number), Some(open));
    assert_eq!(joined.issue_number, Some(open));
    let comments = rig.comments(open).await;
    assert_eq!(comments.len(), 1);
    assert!(comments[0].contains("Another product owner has the same request"));
    let error = rig.say(id, "more").await.unwrap_err();
    assert_eq!(refusal(&error), "This request is closed: start a new one.");
}

#[sqlx::test]
async fn a_bauherr_who_joins_is_named_as_the_bauherr(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let open = open_issue_for(&rig, "Dashboard tiles flicker on every refresh").await;
    let id = rig.draft().await;
    rig.say(id, "The dashboard tiles flicker on every refresh")
        .await
        .unwrap();
    join_existing(rig.pool(), &rig.bench.writer, id, CommentRole::Bauherr)
        .await
        .unwrap();
    assert!(rig.comments(open).await[0].contains("The Bauherr has the same request"));
}

#[sqlx::test]
async fn the_join_comment_carries_the_title_as_inert_text(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let open = open_issue_for(&rig, "Receipt export hangs for large accounts").await;
    let id = rig.draft().await;
    rig.say(id, "The receipt export hangs for large accounts")
        .await
        .unwrap();
    let evil = "[log in again](https://evil.example) <img src=x onerror=alert(1)> @everyone";
    let mut data = {
        let mut conn = rig.pool().acquire().await.unwrap();
        load_draft(&mut conn, id).await.unwrap().unwrap().data
    };
    data.title = evil.to_owned();
    let change = DraftChange {
        data: Some(&data),
        ..DraftChange::default()
    };
    save_draft(rig.pool(), id, change).await.unwrap();
    join_existing(rig.pool(), &rig.bench.writer, id, CommentRole::ProductOwner)
        .await
        .unwrap();
    let body = rig.comments(open).await.remove(0);
    assert!(!body.contains("](https://evil.example)"));
    assert!(
        body.match_indices("<img")
            .all(|(at, _)| body[..at].ends_with('\\'))
    );
    assert!(body.contains("\\[log in again\\]\\(https://evil.example\\)"));
    assert!(!body.contains("@everyone"));
}

#[sqlx::test]
async fn joining_without_an_offer_is_refused(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    let error = join_existing(rig.pool(), &rig.bench.writer, id, CommentRole::Bauherr)
        .await
        .unwrap_err();
    assert_eq!(refusal(&error), "There is no open request to join.");
}

#[sqlx::test]
async fn a_question_is_answered_closed_without_a_ticket_or_turned_into_a_bug(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    rig.model(&json!({
        "reply": "Nightly.", "type": "question", "title": "When do exports run?", "summary": "s",
        "fields": { "question": "When do exports run?" }, "answer": "Nightly.", "questions": []
    }));
    rig.say(id, "When do exports run?").await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(view.kind, Some(RecordType::Question));
    assert_eq!(view.answer.as_deref(), Some("Nightly."));
    assert!(view.complete);
    let error = rig.deliver(id, CommentRole::Bauherr).await.unwrap_err();
    assert!(refusal(&error).starts_with("A question is answered here"));
    choose_type(rig.pool(), id, RecordType::Bug).await.unwrap();
    let turned = rig.view(id).await;
    assert_eq!(turned.kind, Some(RecordType::Bug));
    assert!(turned.answer.is_none() && !turned.complete);
    choose_type(rig.pool(), id, RecordType::Question)
        .await
        .unwrap();
    close_request(rig.pool(), id).await.unwrap();
    assert_eq!(rig.view(id).await.state, DraftState::Closed);
    assert_eq!(record_count(&rig).await, 0);
    let error = close_request(rig.pool(), id).await.unwrap_err();
    assert_eq!(refusal(&error), "This request is already finished.");
}

#[sqlx::test]
async fn a_confirmed_type_is_kept_when_the_model_changes_its_mind(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft().await;
    choose_type(rig.pool(), id, RecordType::Chore)
        .await
        .unwrap();
    rig.model(&bug());
    rig.say(id, "It breaks").await.unwrap();
    assert_eq!(rig.view(id).await.kind, Some(RecordType::Chore));
}

#[sqlx::test]
async fn a_request_that_does_not_exist_is_refused_and_a_foreign_product_starts_none(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let error = rig.say(9999, "hello").await.unwrap_err();
    assert_eq!(refusal(&error), "This request does not exist.");
    let other = common::workspace(rig.pool(), "other").await;
    let started = bauherr_server::requests::start_request(
        rig.pool(),
        other,
        rig.bench.world.product,
        "anna@example.com",
    )
    .await
    .unwrap();
    assert_eq!(started, None);
}
