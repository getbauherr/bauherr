use bauherr_core::events::AppEvent;
use bauherr_core::intake::StoredEvent;
use bauherr_core::record::schema::{TicketRecord, parse_record};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};

pub fn vectors(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/intake/vectors/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let rows: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).expect(&path);
    assert!(!rows.is_empty(), "{name} has no rows");
    rows
}

pub fn to_json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

pub fn at(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}

pub fn event(raw: &Value) -> AppEvent {
    serde_json::from_value(json!({ "type": raw["type"], "data": raw["data"] })).unwrap()
}

pub fn stored(raw: &Value) -> StoredEvent {
    StoredEvent {
        id: raw["id"].as_i64().unwrap(),
        created_at: at(raw["createdAt"].as_str().unwrap()),
        event: event(raw),
    }
}

pub fn record(raw: &Value) -> TicketRecord {
    parse_record(raw).unwrap()
}

/// Every row of a vector file where the port answers differently, as one failure.
pub fn replay(name: &str, answer: impl Fn(&Value) -> Value) {
    let rows = vectors(name);
    let wrong: Vec<String> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let want = row
                .get("out")
                .cloned()
                .unwrap_or_else(|| json!({ "error": row["error"] }));
            let got = answer(row);
            (got != want).then(|| {
                format!(
                    "{name}[{index}] args {}\n  want {want}\n  got  {got}",
                    row["args"]
                )
            })
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} rows differ:\n{}",
        wrong.len(),
        rows.len(),
        wrong.join("\n")
    );
}

/// The row answered with an error, as `replay` expects it.
pub fn thrown(message: &impl ToString) -> Value {
    json!({ "error": message.to_string() })
}
