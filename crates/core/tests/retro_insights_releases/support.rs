use serde_json::Value;

pub fn vectors(name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/retro_insights_releases/vectors/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let rows: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).expect(&path)).expect(&path);
    assert!(!rows.is_empty(), "{name} has no rows");
    rows
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

pub fn date(text: &str) -> chrono::DateTime<chrono::Utc> {
    text.parse().unwrap()
}
