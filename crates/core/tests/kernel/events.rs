use std::collections::BTreeSet;

use bauherr_core::events::{AppEvent, EventType, parse_event};
use serde_json::{Value, json};

use crate::support::{issues, norm, out, replay, to_json, vectors};

#[test]
fn parses_events_exactly_like_the_typescript_schema() {
    replay("parseEvent", |row| {
        let stored = &row["args"][0];
        match parse_event(stored["type"].as_str().unwrap(), stored.get("data")) {
            Ok(event) => out(event),
            Err(error) => issues(&error.issues),
        }
    });
}

#[test]
fn has_a_sample_of_every_event_type_and_stores_each_as_type_and_data() {
    let samples = vectors("samples");
    let kinds: BTreeSet<&str> = samples
        .iter()
        .map(|sample| sample["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.len(), 48);
    assert_eq!(
        kinds,
        EventType::WORDS.iter().map(|(word, _)| *word).collect()
    );
    for sample in samples {
        let event: AppEvent = serde_json::from_value(sample.clone()).unwrap();
        assert_eq!(to_json(&event), norm(&sample));
        assert_eq!(event.kind().as_str(), sample["type"]);
        assert_eq!(norm(&event.data()), norm(&sample["data"]));
        assert_eq!(event.checked().unwrap(), event);
    }
}

#[test]
fn checks_an_event_built_in_code_before_it_is_stored() {
    let padded = AppEvent::OwnerNote {
        note: "  try again \n".to_owned(),
    };
    assert_eq!(
        padded.checked().unwrap(),
        AppEvent::OwnerNote {
            note: "try again".to_owned()
        }
    );
    let blank = AppEvent::OwnerNote {
        note: " ".to_owned(),
    };
    let error = blank.checked().unwrap_err();
    assert_eq!(error.issues[0].path_text(), "data.note");
    assert_eq!(
        error.to_string(),
        "invalid event: data.note: Too small: expected string to have >=1 characters"
    );
}

#[test]
fn refuses_stored_events_through_serde_too() {
    let rows: [Value; 3] = [
        json!({ "type": "ship.exploded", "data": {} }),
        json!({ "type": "intake.asked", "data": { "round": 0 } }),
        json!({ "type": "intake.asked" }),
    ];
    for row in rows {
        assert!(
            serde_json::from_value::<AppEvent>(row.clone()).is_err(),
            "{row}"
        );
    }
}
