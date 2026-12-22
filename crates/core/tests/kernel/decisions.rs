use bauherr_core::decisions::{
    ACCEPT_ANYWAY, AGENT_ASK, ASKS, Answers, BACK_TO_BRIEF, DROP_CRITERIA, DecisionInput, Person,
    STOPPED_ASK, WORKING_ASK, agent_entry, agent_note, answers_problem, asked_of, choices,
    discard_effects, dropped_of, entry, entry_for, events_of, may_decide, not_planned,
    question_key, with_answers, with_comment, with_verify_exits,
};
use bauherr_core::events::AppEvent;
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{CardKind, next};
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::state::{Card, FoldOptions, State};
use chrono::{TimeZone, Utc};
use serde_json::{Value, json};

use crate::support::{
    arg, briefed, document, event, out, replay, test_config, text, thrown, to_json, vectors,
};

fn input(table: &Value) -> DecisionInput {
    let word = |key: &str| table["input"][key].as_str().unwrap().to_owned();
    DecisionInput {
        note: word("note"),
        patch_id: word("patchId"),
        head_sha: word("headSha"),
        question: word("question"),
        criteria: serde_json::from_value(table["input"]["criteria"].clone()).unwrap(),
    }
}

#[test]
fn answers_every_ask_and_choice_with_the_events_of_the_typescript_table() {
    let table = document("decisions");
    let input = input(&table);
    let rows = table["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 36);
    for row in rows {
        let (ask, choice) = (
            row["ask"].as_str().unwrap(),
            row["choice"].as_str().unwrap(),
        );
        let found = entry(ask, choice).unwrap_or_else(|| panic!("{ask} has no {choice}"));
        let flags = json!([found.needs_note, found.keeps_note, found.ends_run]);
        assert_eq!(
            flags,
            json!([row["needsNote"], row["keepsNote"], row["endsRun"]]),
            "{ask} {choice}"
        );
        assert_eq!(
            to_json(&found.events(&input)),
            row["events"],
            "{ask} {choice}"
        );
        let commented = with_comment(&found, found.events(&input), "a comment");
        assert_eq!(
            to_json(&commented),
            row["commented"],
            "{ask} {choice} with a comment"
        );
    }
    let listed: Vec<(&str, &str)> = ASKS
        .iter()
        .flat_map(|ask| choices(ask).into_iter().map(|choice| (*ask, choice)))
        .collect();
    let wanted: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| {
            (
                row["ask"].as_str().unwrap(),
                row["choice"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(listed, wanted);
    assert!(entry("brief", "accept").is_none());
    assert!(entry("question:unknown", "retry").is_none());
}

fn agent_card(options: &[&str]) -> Card {
    Card {
        card: CardKind::Question,
        reason: "agent".to_owned(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        text: Some("Left or right?".to_owned()),
        suggestion: None,
    }
}

#[test]
fn takes_an_option_the_agent_offered_and_no_other() {
    let table = document("decisions");
    let card = agent_card(&["left", "right"]);
    let left = agent_entry(Some(&card), "left").unwrap();
    assert!(!left.needs_note && left.keeps_note && !left.ends_run);
    assert_eq!(
        to_json(&left.events(&input(&table))),
        table["agent"]["events"]
    );
    assert_eq!(
        to_json(&with_comment(
            &left,
            left.events(&input(&table)),
            "a comment"
        )),
        table["agent"]["commented"]
    );
    assert!(agent_entry(Some(&card), "up").is_none());
    assert!(agent_entry(None, "left").is_none());
}

fn log(kinds: &[(&str, Value)]) -> Vec<AppEvent> {
    kinds
        .iter()
        .map(|(kind, data)| event(kind, data.clone()))
        .collect()
}

fn in_verify() -> Vec<AppEvent> {
    log(&[
        ("intake.accepted", json!({})),
        ("brief.submitted", json!({ "runId": "r1" })),
        ("brief.approved", json!({ "by": "owner" })),
        (
            "build.submitted",
            json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "pr": 12 }),
        ),
    ])
}

fn asked(state: &State) -> Option<String> {
    let record = briefed();
    asked_of(&next(&record, state, &test_config(), &[]), state)
}

#[test]
fn names_what_the_ticket_asks_and_finds_the_entry_as_the_ticket_stands() {
    let folded = |events: &[AppEvent]| fold(events, FoldOptions::default());
    let question = |reason: &str, options: Value| {
        event(
            "question.asked",
            json!({ "reason": reason, "options": options, "text": "Which?" }),
        )
    };

    let building = folded(&in_verify()[..3]);
    assert_eq!(asked(&building).as_deref(), Some(WORKING_ASK));
    let back = entry_for(WORKING_ASK, BACK_TO_BRIEF, &building).unwrap();
    assert!(back.needs_note && back.ends_run);
    assert_eq!(asked(&folded(&[])), None);

    let failed = json!({ "stage": "build", "runId": "r1", "reason": "no result" });
    let mut twice_failed = in_verify()[..3].to_vec();
    twice_failed.extend(log(&[
        ("run.failed", failed.clone()),
        ("run.failed", failed),
    ]));
    assert_eq!(
        asked(&folded(&twice_failed)).as_deref(),
        Some("question:failed-runs")
    );
    twice_failed.push(question("failed-runs", json!(["retry", "discard"])));
    assert_eq!(
        asked(&folded(&twice_failed)).as_deref(),
        Some("question:failed-runs")
    );

    let mut verifying = in_verify();
    verifying.push(question("agent", json!(["left", "right"])));
    let state = folded(&verifying);
    assert_eq!(
        state.card.as_ref().unwrap().options,
        ["left", "right", DROP_CRITERIA, ACCEPT_ANYWAY]
    );
    assert_eq!(asked(&state).as_deref(), Some(AGENT_ASK));
    assert!(entry_for(AGENT_ASK, ACCEPT_ANYWAY, &state).is_some());
    assert!(entry_for(AGENT_ASK, "up", &state).is_none());
    let left = entry_for(AGENT_ASK, "left", &state).unwrap();
    let events = events_of(&left, &state, "because", &[]);
    let note = "Question: Which?\nAnswer: left\nbecause";
    assert_eq!(
        to_json(&events),
        json!([
            { "type": "question.answered", "data": { "option": "left" } },
            { "type": "owner.note", "data": { "note": note } },
        ])
    );
    let overridden = events_of(
        &entry_for(AGENT_ASK, ACCEPT_ANYWAY, &state).unwrap(),
        &state,
        "ok",
        &[],
    );
    assert_eq!(
        to_json(&overridden),
        json!([
            { "type": "question.answered", "data": { "option": "accept-anyway" } },
            { "type": "owner.note", "data": { "note": "ok" } },
            { "type": "verify.overridden", "data": { "patchId": "p1", "headSha": "h1" } },
        ])
    );

    let mut asking_in_build = in_verify()[..3].to_vec();
    asking_in_build.push(question("agent", json!(["left", "right"])));
    let state = folded(&asking_in_build);
    assert!(entry_for(AGENT_ASK, ACCEPT_ANYWAY, &state).is_none());
    assert!(entry_for(AGENT_ASK, BACK_TO_BRIEF, &state).is_some());

    let mut merged = in_verify();
    merged.extend(log(&[
        ("ship.merged", json!({ "sha": "abc" })),
        (
            "question.asked",
            json!({ "reason": "stopped", "options": ["retry", "discard"] }),
        ),
    ]));
    let state = folded(&merged);
    assert!(entry_for(STOPPED_ASK, BACK_TO_BRIEF, &state).is_none());
    assert!(entry_for(STOPPED_ASK, "retry", &state).is_some());
}

fn answers(value: &Value) -> Answers {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn judges_answers_and_dropped_criteria_like_typescript() {
    replay("answersProblem", |row| {
        let record: TicketRecord = arg(row, 0);
        out(answers_problem(
            &record,
            &answers(&row["args"][1]),
            &answers(&row["args"][2]),
        ))
    });
    replay("droppedOf", |row| {
        let record: TicketRecord = arg(row, 1);
        let criteria: Vec<String> =
            serde_json::from_value(row["args"][0]["criteria"].clone()).unwrap_or_default();
        dropped_of(
            row["args"][0]["choice"].as_str().unwrap(),
            &criteria,
            &record,
        )
        .map_or_else(|error| thrown(&error), out)
    });
}

fn person(value: &Value) -> Person {
    Person {
        id: value["id"].as_str().unwrap().to_owned(),
        role: value["role"].as_str().unwrap().to_owned(),
        workspace_ids: serde_json::from_value(value["workspaceIds"].clone()).unwrap(),
        name: value["name"].as_str().map(str::to_owned),
    }
}

#[test]
fn lets_only_a_bauherr_of_the_workspace_decide() {
    replay("mayDecide", |row| {
        out(may_decide(&person(&row["args"][0]), arg(row, 1)))
    });
    replay("notPlanned", |row| {
        out(not_planned(
            &text(row, 0),
            &person(&row["args"][1]),
            row["args"][2].as_str(),
        ))
    });
    let sam = person(&json!({ "id": "1", "role": "bauherr", "workspaceIds": [1] }));
    assert_eq!(
        discard_effects(Some("brief"), "discard", &sam),
        not_planned("Discarded", &sam, None)
    );
    assert_eq!(
        discard_effects(Some("question:parked"), "discard", &sam),
        []
    );
    assert_eq!(discard_effects(Some("brief"), "approve", &sam), []);
    assert_eq!(discard_effects(None, "discard", &sam), []);
}

#[test]
fn keys_questions_and_words_agent_notes() {
    replay("questionKey", |row| out(question_key(&text(row, 0))));
    replay("withVerifyExits", |row| {
        out(with_verify_exits(&arg::<Vec<String>>(row, 0), arg(row, 1)))
    });
    replay("agentNote", |row| {
        out(agent_note(&text(row, 0), &text(row, 1), &text(row, 2)))
    });
}

#[test]
fn stamps_the_owner_answers_on_the_decisions() {
    let rows = vectors("answersProblem");
    let record: TicketRecord = serde_json::from_value(rows[0]["args"][0].clone()).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 19, 10, 0, 5).unwrap();
    let stamped = with_answers(
        &record,
        &answers(&json!({ "d1": "b" })),
        &answers(&json!({ "d2": "  mine  " })),
        now,
    );
    let at = "2026-11-19T10:00:05.000Z";
    assert_eq!(to_json(&stamped[0])["answer"], "b");
    assert_eq!(to_json(&stamped[0])["at"], at);
    assert_eq!(to_json(&stamped[0]).get("text"), None);
    let own = to_json(&stamped[1]);
    assert_eq!(
        json!([own["answer"], own["text"], own["by"], own["at"]]),
        json!(["own-answer", "mine", "owner", at])
    );
    assert_eq!(stamped[2], record.decisions[2]);
    let mut patched = record.clone();
    patched.decisions = stamped;
    assert!(bauherr_core::record::schema::parse_record(&patched.to_value()).is_ok());
}
