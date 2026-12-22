use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub fn vectors(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/rules/vectors/{name}.json",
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

pub fn from<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{error}: {value}"))
}

pub fn strings(value: &Value) -> Vec<String> {
    from(value)
}

/// The TypeScript's `{ ok }` / `{ error }` answer of a call that may throw.
pub fn answer<T: Serialize, E: ToString>(result: Result<T, E>) -> Value {
    match result {
        Ok(value) => json!({ "ok": to_json(&value) }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

pub fn same(got: &Value, expected: &Value, what: &Value) {
    assert_eq!(norm(got), norm(expected), "{what}");
}
