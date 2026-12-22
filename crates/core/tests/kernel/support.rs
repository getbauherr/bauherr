use std::fmt::Debug;

use bauherr_core::events::AppEvent;
use bauherr_core::lifecycle::{Blocker, BlockerState, Caps, Config, Step};
use bauherr_core::limits::read::Issue;
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::state::FoldOptions;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub fn vectors(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/kernel/vectors/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let rows: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).expect(&path);
    assert!(!rows.is_empty(), "{name} has no rows");
    rows
}

/// Whole floats as integers, so `1.0` and `1` compare equal like in JavaScript.
pub fn norm(value: &Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            #[allow(clippy::cast_possible_truncation)]
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 9e15 => {
                json!(float as i64)
            }
            _ => value.clone(),
        },
        Value::Array(items) => Value::Array(items.iter().map(norm).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| (key.clone(), norm(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn to_json(value: &impl Serialize) -> Value {
    norm(&serde_json::to_value(value).unwrap())
}

pub fn arg<T: DeserializeOwned>(row: &Value, index: usize) -> T {
    let value = row["args"].get(index).cloned().unwrap_or(Value::Null);
    serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("argument {index} {value}: {error}"))
}

pub fn text(row: &Value, index: usize) -> String {
    arg(row, index)
}

pub fn document(name: &str) -> Value {
    let path = format!(
        "{}/tests/kernel/vectors/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).expect(&path)
}

pub fn replay(name: &str, answer: impl Fn(&Value) -> Value) {
    replay_as(name, |answer| answer, answer);
}

/// Runs every row of a vector file and reports the rows where the port answers differently;
/// `same` brings both answers to one shape first.
pub fn replay_as(name: &str, same: impl Fn(Value) -> Value, answer: impl Fn(&Value) -> Value) {
    let rows = vectors(name);
    let wrong: Vec<String> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let (got, want) = (same(norm(&answer(row))), same(norm(&expected(row))));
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

/// What TypeScript answered, in one shape: a value, the issues of a schema, or the error it threw.
fn expected(row: &Value) -> Value {
    let fields = row.as_object().unwrap();
    if let Some(issues) = fields.get("issues") {
        return json!({ "issues": issues });
    }
    if let Some(error) = fields.get("err") {
        return json!({ "err": error });
    }
    json!({ "out": fields.get("ok").or(fields.get("out")).cloned().unwrap_or(Value::Null) })
}

pub fn out(value: impl Serialize) -> Value {
    json!({ "out": to_json(&value) })
}

pub fn issues(issues: &[Issue]) -> Value {
    let pairs: Vec<Value> = issues
        .iter()
        .map(|issue| json!([issue.path_text(), issue.message]))
        .collect();
    json!({ "issues": pairs })
}

/// An error as TypeScript reports it: the class name and the sentence.
pub fn thrown(error: &(impl Debug + ToString)) -> Value {
    let name = format!("{error:?}").split('(').next().unwrap().to_owned();
    json!({ "err": { "name": name, "message": error.to_string() } })
}

pub fn config(value: &Value) -> Config {
    let texts = |key: &str| serde_json::from_value(value[key].clone()).unwrap_or_default();
    let flag = |key: &str| value[key].as_bool().unwrap();
    let int = |value: &Value| value.as_i64().unwrap();
    Config {
        caps: Caps {
            verify_rounds: int(&value["caps"]["verifyRounds"]),
            reporter_rounds: int(&value["caps"]["reporterRounds"]),
            failed_runs: int(&value["caps"]["failedRuns"]),
        },
        risk_areas: texts("riskAreas"),
        deploy_checks: flag("deployChecks"),
        deploy_names: texts("deployNames"),
        deploy_wait_minutes: int(&value["deployWaitMinutes"]),
        required_checks: flag("requiredChecks"),
        required_check_names: texts("requiredCheckNames"),
        auto_close: flag("autoClose"),
    }
}

pub fn test_config() -> Config {
    config(&json!({
        "caps": { "verifyRounds": 2, "reporterRounds": 2, "failedRuns": 2 },
        "riskAreas": ["security"],
        "deployChecks": false,
        "deployNames": [],
        "deployWaitMinutes": 60,
        "requiredChecks": true,
        "autoClose": true,
    }))
}

pub fn blockers(value: Option<&Value>) -> Vec<Blocker> {
    let blocker = |value: &Value| Blocker {
        number: value["number"].as_i64().unwrap(),
        state: BlockerState::from_word(value["state"].as_str().unwrap()).unwrap(),
    };
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().map(blocker).collect())
        .unwrap_or_default()
}

pub fn fold_options(value: Option<&Value>) -> FoldOptions {
    let flag = |key: &str, default: bool| {
        value
            .and_then(|v| v.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    FoldOptions {
        required_checks: flag("requiredChecks", true),
        deploy_checks: flag("deployChecks", false),
    }
}

pub fn step_json(step: &Step) -> Value {
    match step {
        Step::Run { stage, role } => json!({ "kind": "run", "stage": stage, "role": role }),
        Step::Card {
            card,
            reason,
            options,
            text: None,
        } => {
            json!({ "kind": "card", "card": card, "reason": reason, "options": options })
        }
        Step::Card {
            card,
            reason,
            options,
            text: Some(text),
        } => {
            json!({ "kind": "card", "card": card, "reason": reason, "options": options, "text": text })
        }
        Step::Emit { event } => json!({ "kind": "emit", "event": event }),
        Step::Merge => json!({ "kind": "effect", "effect": "merge" }),
        Step::Wait { on } => json!({ "kind": "wait", "on": on }),
        Step::Done => json!({ "kind": "done" }),
    }
}

#[allow(clippy::needless_pass_by_value)]
pub fn event(kind: &str, data: Value) -> AppEvent {
    serde_json::from_value(json!({ "type": kind, "data": data })).unwrap()
}

pub fn samples() -> Vec<AppEvent> {
    vectors("samples")
        .into_iter()
        .map(|sample| serde_json::from_value(sample).unwrap())
        .collect()
}

pub fn briefed() -> TicketRecord {
    serde_json::from_value(document("briefed")).unwrap()
}
