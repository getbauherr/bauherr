use bauherr_core::decisions::{DecisionError, Person};
use bauherr_core::events::{AppEvent, RefineStatus};
use bauherr_core::lifecycle::CardKind;
use bauherr_core::record::schema::{Decision, RecordField, TicketRecord};
use bauherr_core::refine::{
    AnswerInput, MAX_DECISIONS, PinInput, PinView, RefineOutput, answer_from, assert_brief_open,
    failure_reason, open_decision, parse_refine, pin_from, plan_turn, retry_from, settle,
};
use serde_json::{Value, json};

use crate::refine_prompt::from_of;
use crate::support::{record, to_json, vectors};

fn open_record() -> TicketRecord {
    record(&vectors("refine_record")[0])
}

fn settled_record() -> TicketRecord {
    let mut raw = vectors("refine_record")[0].clone();
    raw["decisions"][1]["answer"] = json!("a");
    raw["decisions"][1]["by"] = json!("owner");
    raw["decisions"][1]["at"] = json!("2026-11-19T10:00:00.000Z");
    record(&raw)
}

fn with_decisions(count: usize) -> TicketRecord {
    let mut record = settled_record();
    let template: Decision = record.decisions[0].clone();
    record.decisions = (1..=count)
        .map(|n| Decision {
            id: format!("d{n}"),
            ..template.clone()
        })
        .collect();
    record
}

fn output(extra: &Value) -> RefineOutput {
    let mut body =
        json!({ "reply": "Changed.", "status": "ask", "topics": ["rollout"], "refs": ["goal"] });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    parse_refine(&body.to_string()).unwrap()
}

fn next(recommended: i64) -> Value {
    json!({ "next": { "ref": "risk", "why": "A one-way door.", "question": "Ship at once?",
        "options": [{ "label": "Yes", "detail": "Fast." }, { "label": "Behind a setting" }, { "label": "Never" }],
        "recommended": recommended } })
}

#[test]
fn adds_the_next_question_as_the_next_decision() {
    let settled = settle(&settled_record().decisions, &output(&next(2)));
    assert_eq!(settled.status, RefineStatus::Ask);
    let asked = settled.asked.unwrap();
    assert_eq!(
        (
            asked.id.as_str(),
            asked.recommended.as_str(),
            asked.part.as_deref()
        ),
        ("d3", "b", Some("risk"))
    );
    assert_eq!(asked.why.as_deref(), Some("A one-way door."));
    let options: Vec<(&str, &str, Option<&str>)> = asked
        .options
        .iter()
        .map(|o| (o.id.as_str(), o.label.as_str(), o.preview.as_deref()))
        .collect();
    assert_eq!(
        options,
        [
            ("a", "Yes", Some("Fast.")),
            ("b", "Behind a setting", None),
            ("c", "Never", None)
        ]
    );
    assert!(asked.answer.is_none());
}

#[test]
fn asks_nothing_new_while_a_question_is_open() {
    let settled = settle(&open_record().decisions, &output(&next(1)));
    assert_eq!((settled.status, settled.asked), (RefineStatus::Ask, None));
}

#[test]
fn turns_to_done_when_there_is_no_room_or_no_question() {
    let full = with_decisions(MAX_DECISIONS);
    assert_eq!(
        settle(&full.decisions, &output(&next(1))).status,
        RefineStatus::Done
    );
    let eleven = with_decisions(MAX_DECISIONS - 1);
    assert_eq!(
        settle(&eleven.decisions, &output(&next(1)))
            .asked
            .unwrap()
            .id,
        "d12"
    );
    let mut no_next = output(&json!({ "status": "done" }));
    no_next.status = RefineStatus::Ask;
    assert_eq!(
        settle(&settled_record().decisions, &no_next).status,
        RefineStatus::Done
    );
}

#[test]
fn keeps_done_and_rewrite_as_the_model_said_them() {
    for status in ["done", "rewrite"] {
        let out = output(&json!({ "status": status }));
        let settled = settle(&open_record().decisions, &out);
        assert_eq!(settled.status.as_str(), status);
        assert!(settled.asked.is_none());
    }
}

fn answered(text: &str) -> bauherr_core::events::RefineFrom {
    from_of(&json!({ "kind": "answer", "text": text, "decisionId": "d2" }))
}

#[test]
fn plans_a_turn_with_its_event_fields_and_new_question() {
    let record = settled_record();
    let from = from_of(
        &json!({ "kind": "pin", "text": "here", "pin": { "n": 2, "attachment": 9, "x": 1, "y": 2 } }),
    );
    let out = output(&json!({
        "patch": { "goal": "A new goal." }, "refs": ["goal", "step1"], "next": next(1)["next"],
    }));
    let plan = plan_turn(&record, &from, &out, false).unwrap();
    assert_eq!(
        plan.fields.fields(),
        [RecordField::Goal, RecordField::Decisions]
    );
    assert_eq!(plan.status, RefineStatus::Ask);
    let event = to_json(&plan.event(Some(5)));
    assert_eq!(event["type"], "brief.refined");
    assert_eq!(event["data"]["refs"], json!(["pin2", "goal", "step1"]));
    assert_eq!(event["data"]["asked"], "d3");
    assert_eq!(event["data"]["mockup"], 5);
    assert_eq!(event["data"]["changes"], json!(["Changed: Goal"]));
    assert_eq!(event["data"]["topics"], json!(["rollout"]));
}

#[test]
fn drops_the_mockup_of_a_ticket_that_may_not_have_one() {
    let out = output(&json!({ "status": "done", "patch": { "mockup": "<html></html>" } }));
    let from = answered("x");
    assert_eq!(
        plan_turn(&open_record(), &from, &out, false)
            .unwrap()
            .mockup_html,
        None
    );
    let plan = plan_turn(&open_record(), &from, &out, true).unwrap();
    assert_eq!(plan.mockup_html.as_deref(), Some("<html></html>"));
    assert_eq!(plan.event(None).kind().as_str(), "brief.refined");
}

#[test]
fn clears_the_topics_of_a_done_turn_and_keeps_at_most_six_refs() {
    let out = output(
        &json!({ "status": "done", "topics": ["a"], "refs": ["goal", "risk", "out", "c1", "c2", "c3"],
        "patch": { "plan": { "add": ["x"] } } }),
    );
    let plan = plan_turn(&open_record(), &answered("x"), &out, false).unwrap();
    let AppEvent::BriefRefined {
        topics,
        refs,
        asked,
        ..
    } = plan.event(None)
    else {
        panic!()
    };
    assert!(topics.is_empty() && asked.is_none());
    assert_eq!(refs, ["goal", "risk", "out", "c1", "c2", "c3"]);
}

#[test]
fn refuses_a_turn_whose_patch_names_a_missing_criterion() {
    let out = output(&json!({ "status": "done", "patch": { "criteria": { "remove": ["c9"] } } }));
    assert!(plan_turn(&open_record(), &answered("x"), &out, false).is_err());
}

#[test]
fn stores_a_failure_reason_of_at_most_300_characters() {
    assert_eq!(failure_reason("  "), "unknown error");
    assert_eq!(failure_reason(""), "unknown error");
    assert_eq!(failure_reason("boom"), "boom");
    assert_eq!(failure_reason(&"x".repeat(400)).len(), 300);
}

fn owner() -> Person {
    Person {
        id: "p1".to_owned(),
        role: "bauherr".to_owned(),
        workspace_ids: vec![1],
        name: None,
    }
}

#[test]
fn lets_only_an_owner_answer_while_the_brief_waits() {
    assert!(assert_brief_open(&owner(), 1, 5, Some(CardKind::Brief)).is_ok());
    let outsider = Person {
        workspace_ids: vec![2],
        ..owner()
    };
    assert_eq!(
        assert_brief_open(&outsider, 1, 5, Some(CardKind::Brief)).unwrap_err(),
        DecisionError::NotAllowedToDecide(
            "Person p1 may not decide on record 5: ask a Bauherr of it.".to_owned()
        )
    );
    for card in [None, Some(CardKind::Result)] {
        assert_eq!(
            assert_brief_open(&owner(), 1, 5, card).unwrap_err(),
            DecisionError::InvalidDecision(
                "The ticket is not waiting on a Brief decision: reload the page.".to_owned()
            )
        );
    }
}

fn input(raw: &Value) -> AnswerInput {
    AnswerInput::parse(raw).unwrap()
}

#[test]
fn reads_an_answer_as_an_option_or_in_own_words_never_both() {
    let option = input(&json!({ "recordId": 5, "decisionId": "d2", "option": "b" }));
    let own =
        input(&json!({ "recordId": 5, "decisionId": "d2", "own": "  my words  ", "ref": "step2" }));
    assert_eq!(
        (
            option.option.as_deref(),
            own.own.as_deref(),
            own.reference.as_deref()
        ),
        (Some("b"), Some("my words"), Some("step2"))
    );
    for bad in [
        json!({ "recordId": 5, "decisionId": "d2" }),
        json!({ "recordId": 5, "decisionId": "d2", "option": "a", "own": "x" }),
    ] {
        assert_eq!(
            AnswerInput::parse(&bad).unwrap_err()[0].message,
            "give an option or an own answer"
        );
    }
    assert!(
        AnswerInput::parse(&json!({ "recordId": 0, "decisionId": "d2", "option": "a" })).is_err()
    );
    assert!(AnswerInput::parse(&json!({ "recordId": 5, "decisionId": "d2", "own": " " })).is_err());
    assert!(
        AnswerInput::parse(&json!({ "recordId": 5, "decisionId": "d2", "own": "x".repeat(301) }))
            .is_err()
    );
}

#[test]
fn turns_an_answer_into_what_the_model_is_told() {
    let record = open_record();
    let by_option = input(&json!({ "recordId": 5, "decisionId": "d2", "option": "b" }));
    let decision = open_decision(&record.decisions, &by_option).unwrap();
    let from = to_json(&answer_from(decision, &by_option));
    assert_eq!(
        from,
        json!({ "kind": "answer", "text": "On disk", "decisionId": "d2", "ref": "step2" })
    );
    let own = input(&json!({ "recordId": 5, "decisionId": "d2", "own": "Why?", "ref": "risk" }));
    assert_eq!(
        to_json(&answer_from(decision, &own)),
        json!({ "kind": "own", "text": "Why?", "decisionId": "d2", "ref": "risk" })
    );
}

#[test]
fn refuses_an_answer_to_a_question_that_is_not_open_or_an_option_that_is_not_its() {
    let record = open_record();
    let missing = |decision: &str, option: &str| {
        input(&json!({ "recordId": 5, "decisionId": decision, "option": option }))
    };
    for (given, want) in [
        (
            missing("d1", "a"),
            "d1 is not an open question of this Brief: reload the page.",
        ),
        (
            missing("d9", "a"),
            "d9 is not an open question of this Brief: reload the page.",
        ),
        (
            missing("d2", "z"),
            "z is not an option of d2: pick one of its options.",
        ),
    ] {
        assert_eq!(
            open_decision(&record.decisions, &given).unwrap_err(),
            DecisionError::InvalidDecision(want.to_owned())
        );
    }
}

#[test]
fn numbers_pins_after_the_pins_so_far_and_only_on_the_newest_mockup() {
    let pins = [1, 2].map(|n| PinView {
        n,
        attachment: 9,
        x: 1.0,
        y: 1.0,
        text: "t".to_owned(),
    });
    let given = PinInput::parse(
        &json!({ "recordId": 5, "attachment": 9, "x": 12.5, "y": 40, "text": " here " }),
    )
    .unwrap();
    let from = pin_from(&given, Some(9), &pins).unwrap();
    assert_eq!(
        to_json(&from),
        json!({ "kind": "pin", "text": "here", "pin": { "n": 3, "attachment": 9, "x": 12.5, "y": 40 } })
    );
    assert_eq!(
        to_json(&pin_from(&given, Some(9), &[]).unwrap())["pin"]["n"],
        1
    );
    assert_eq!(
        pin_from(&given, Some(10), &pins).unwrap_err(),
        DecisionError::InvalidDecision(
            "That mockup has a newer version: reload the page and comment on it.".to_owned()
        )
    );
    assert!(pin_from(&given, None, &pins).is_err());
    assert!(
        PinInput::parse(&json!({ "recordId": 5, "attachment": 9, "x": 101, "y": 0, "text": "t" }))
            .is_err()
    );
}

#[test]
fn retries_a_failed_refinement_once() {
    let view = crate::refine_view::view_of(2);
    let again = retry_from(&view.failed, view.failed[0].id).unwrap();
    assert_eq!(again.text, "In memory");
    assert_eq!(
        retry_from(&view.failed, 99).unwrap_err(),
        DecisionError::InvalidDecision(
            "That refinement already went through: reload the page.".to_owned()
        )
    );
}
