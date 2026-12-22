use bauherr_core::events::{RefineFrom, RefineKind, RefinePin, RefineStatus};
use bauherr_core::refine::{
    MAX_DECISIONS, RefineContext, RefineTurnView, TurnOwner, message_of, system_of,
};
use serde_json::{Value, json};

use crate::support::{record, replay};

pub fn turn(raw: &Value) -> RefineTurnView {
    RefineTurnView {
        id: raw["id"].as_i64().unwrap(),
        at: raw["at"].as_str().unwrap().to_owned(),
        owner: TurnOwner {
            text: raw["owner"]["text"].as_str().unwrap().to_owned(),
            reference: None,
        },
        reply: raw["reply"].as_str().unwrap().to_owned(),
        refs: Vec::new(),
        status: RefineStatus::Ask,
        changes: Vec::new(),
    }
}

pub fn from_of(raw: &Value) -> RefineFrom {
    let pin = raw.get("pin").map(|pin| RefinePin {
        n: pin["n"].as_i64().unwrap(),
        attachment: pin["attachment"].as_i64().unwrap(),
        x: pin["x"].as_f64().unwrap(),
        y: pin["y"].as_f64().unwrap(),
    });
    RefineFrom {
        kind: RefineKind::from_word(raw["kind"].as_str().unwrap()).unwrap(),
        text: raw["text"].as_str().unwrap().to_owned(),
        decision_id: raw
            .get("decisionId")
            .map(|id| id.as_str().unwrap().to_owned()),
        reference: raw.get("ref").map(|id| id.as_str().unwrap().to_owned()),
        pin,
    }
}

#[test]
fn writes_the_system_prompt_like_the_typescript() {
    replay("refine_system", |row| {
        let given = &row["args"][0];
        let record = record(&given["record"]);
        let turns: Vec<RefineTurnView> = given["turns"]
            .as_array()
            .unwrap()
            .iter()
            .map(turn)
            .collect();
        let context = RefineContext {
            record: &record,
            turns: &turns,
            mockup_html: given["mockupHtml"].as_str(),
            can_mockup: given["canMockup"].as_bool().unwrap(),
            number: given["number"].as_i64().unwrap(),
        };
        json!(system_of(&context))
    });
}

#[test]
fn snapshots_the_system_prompt_of_a_ticket_with_a_mockup() {
    let given = &crate::support::vectors("refine_system")[1]["args"][0];
    let record = record(&given["record"]);
    let turns: Vec<RefineTurnView> = given["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(turn)
        .collect();
    let context = RefineContext {
        record: &record,
        turns: &turns,
        mockup_html: given["mockupHtml"].as_str(),
        can_mockup: true,
        number: 12,
    };
    insta::assert_snapshot!(system_of(&context));
}

#[test]
fn tells_the_model_the_last_six_turns_and_how_many_questions_are_left() {
    let given = &crate::support::vectors("refine_system")[1]["args"][0];
    let record = record(&given["record"]);
    let turns: Vec<RefineTurnView> = given["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(turn)
        .collect();
    let context = RefineContext {
        record: &record,
        turns: &turns,
        mockup_html: None,
        can_mockup: false,
        number: 1,
    };
    let facts = bauherr_core::refine::context_of(&context);
    let facts: Value = serde_json::from_str(&facts).unwrap();
    assert_eq!(facts["turns"].as_array().unwrap().len(), 6);
    assert_eq!(facts["turns"][0]["owner"], "owner says 2");
    assert_eq!(facts["room"], MAX_DECISIONS - 2);
}

#[test]
fn words_what_the_owner_said_like_the_typescript() {
    replay("refine_message", |row| {
        json!(message_of(&from_of(&row["args"][0])))
    });
}
