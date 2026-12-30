//! The JSON Schema a run is handed against the reader that judges its answer: every limit, word
//! list, pattern, required key and kind the schema states is probed on a full sample result.

use std::collections::BTreeSet;

use bauherr_core::stages::{ModuleKey, parse_result};
use serde_json::{Value, json};

use Want::{Accepted, Fine, Refused};

/// `Fine` asks only that nothing is said about the changed place: a rule across fields may speak elsewhere.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Want {
    Refused,
    Accepted,
    Fine,
}

struct Probe {
    what: String,
    path: Vec<String>,
    value: Option<Value>,
    want: Want,
}

struct Walk {
    seen: BTreeSet<String>,
    probes: Vec<Probe>,
}

fn fits(schema: &Value, at: &Value) -> bool {
    match schema["type"].as_str() {
        Some("object") => schema["required"].as_array().is_some_and(|keys| {
            keys.iter()
                .all(|key| at.get(key.as_str().unwrap()).is_some())
        }),
        Some("string") => at.is_string(),
        Some("integer") => at.is_i64(),
        Some("boolean") => at.is_boolean(),
        Some("array") => at.is_array(),
        Some("null") => at.is_null(),
        other => panic!("schema type {other:?}"),
    }
}

fn below(path: &[String], key: &str) -> Vec<String> {
    path.iter().cloned().chain([key.to_owned()]).collect()
}

impl Walk {
    fn probe(&mut self, what: &str, path: &[String], value: Option<Value>, want: Want) {
        self.probes.push(Probe {
            what: what.to_owned(),
            path: path.to_vec(),
            value,
            want,
        });
    }

    fn node(&mut self, schema: &Value, at: &Value, path: &[String], pointer: &str) {
        self.seen.insert(pointer.to_owned());
        if let Some(branches) = schema["anyOf"].as_array() {
            for (index, branch) in branches.iter().enumerate() {
                let pointer = format!("{pointer}/anyOf/{index}");
                if branch["type"] == "null" {
                    self.seen.insert(pointer);
                } else if fits(branch, at) {
                    self.node(branch, at, path, &pointer);
                }
            }
            return;
        }
        assert!(fits(schema, at), "the sample does not fit {pointer}: {at}");
        let size = |key: &str| {
            schema[key]
                .as_u64()
                .map(|size| usize::try_from(size).unwrap())
        };
        match schema["type"].as_str().unwrap() {
            "string" if schema.get("enum").is_some() => {
                self.probe("enum", path, Some(json!("no-such-word")), Refused);
                for word in schema["enum"].as_array().unwrap() {
                    self.probe("enum", path, Some(word.clone()), Fine);
                }
            }
            "string" if schema.get("pattern").is_some() => {
                self.probe("pattern", path, Some(json!("x")), Refused);
            }
            "string" => {
                if let Some(max) = size("maxLength") {
                    self.probe("maxLength", path, Some(json!("x".repeat(max))), Accepted);
                    self.probe("maxLength", path, Some(json!("x".repeat(max + 1))), Refused);
                }
                if let Some(min) = size("minLength") {
                    self.probe("minLength", path, Some(json!("x".repeat(min))), Accepted);
                    self.probe("minLength", path, Some(json!("x".repeat(min - 1))), Refused);
                }
            }
            "integer" => {
                let low = schema["exclusiveMinimum"].as_i64().unwrap();
                let high = schema["maximum"].as_i64().unwrap();
                self.probe("exclusiveMinimum", path, Some(json!(low)), Refused);
                self.probe("exclusiveMinimum", path, Some(json!(low + 1)), Accepted);
                self.probe("maximum", path, Some(json!(high)), Accepted);
                self.probe("maximum", path, Some(json!(high + 1)), Refused);
                self.probe("integer", path, Some(json!(1.5)), Refused);
            }
            "array" => {
                let items = at.as_array().unwrap();
                let of = |many: usize| Some(Value::Array(vec![items[0].clone(); many]));
                if let Some(max) = size("maxItems") {
                    self.probe("maxItems", path, of(max), Fine);
                    self.probe("maxItems", path, of(max + 1), Refused);
                }
                if let Some(min) = size("minItems") {
                    self.probe("minItems", path, of(min), Fine);
                    self.probe("minItems", path, of(min - 1), Refused);
                }
                let (path, pointer) = (below(path, "0"), format!("{pointer}/items"));
                self.kind(&schema["items"], &path);
                self.node(&schema["items"], &items[0], &path, &pointer);
            }
            "object" => {
                for key in schema["required"].as_array().unwrap() {
                    self.probe(
                        "required",
                        &below(path, key.as_str().unwrap()),
                        None,
                        Refused,
                    );
                }
                let unknown = if schema["additionalProperties"] == false {
                    Refused
                } else {
                    Accepted
                };
                let (key, value) = (below(path, "noSuchKey"), Some(json!(1)));
                self.probe("additionalProperties", &key, value, unknown);
                for (key, part) in schema["properties"].as_object().unwrap() {
                    let (path, pointer) = (below(path, key), format!("{pointer}/properties/{key}"));
                    let Some(given) = at.get(key) else { continue };
                    if part.get("default").is_some() {
                        self.probe("default", &path, None, Accepted);
                    }
                    self.kind(part, &path);
                    self.node(part, given, &path, &pointer);
                }
            }
            _ => {}
        }
    }

    fn kind(&mut self, schema: &Value, path: &[String]) {
        let other = if schema["type"] == "boolean" {
            json!("x")
        } else {
            json!(true)
        };
        self.probe("type", path, Some(other), Refused);
    }
}

fn nodes(schema: &Value, pointer: &str, all: &mut BTreeSet<String>) {
    all.insert(pointer.to_owned());
    for (key, part) in schema["properties"].as_object().into_iter().flatten() {
        nodes(part, &format!("{pointer}/properties/{key}"), all);
    }
    if let Some(items) = schema.get("items") {
        nodes(items, &format!("{pointer}/items"), all);
    }
    for (index, branch) in schema["anyOf"].as_array().into_iter().flatten().enumerate() {
        nodes(branch, &format!("{pointer}/anyOf/{index}"), all);
    }
}

fn changed(sample: &Value, path: &[String], value: Option<Value>) -> Value {
    let mut whole = sample.clone();
    let (last, parents) = path.split_last().unwrap();
    let mut at = &mut whole;
    for key in parents {
        at = match at {
            Value::Array(items) => &mut items[key.parse::<usize>().unwrap()],
            other => &mut other[key.as_str()],
        };
    }
    match (at, value) {
        (Value::Array(items), Some(value)) => items[last.parse::<usize>().unwrap()] = value,
        (Value::Object(fields), Some(value)) => {
            fields.insert(last.clone(), value);
        }
        (Value::Object(fields), None) => {
            fields.remove(last);
        }
        (other, _) => panic!("cannot change {last} of {other}"),
    }
    whole
}

fn samples(key: ModuleKey) -> Vec<Value> {
    let finding = json!({
        "id": "f1", "axis": "spec", "text": "the filter drops rows", "status": "open",
        "evidence": { "kind": "repro", "pointer": "open /list" }, "followUp": false,
    });
    match key {
        ModuleKey::Intake => vec![
            json!({
                "outcome": "needs-info", "type": "bug", "reason": "unclear",
                "questions": [{ "text": "Which page?", "suggested": "The list" }],
            }),
            json!({ "outcome": "duplicate", "type": "bug", "reason": "known", "duplicateOf": 3 }),
        ],
        ModuleKey::Brief => {
            let criterion =
                json!({ "text": "rows stay", "verify": { "kind": "test", "how": "a test" } });
            vec![json!({
                "goal": "Keep the rows",
                "criteria": [criterion, criterion, criterion],
                "constraints": ["no new dependency"],
                "outOfScope": ["the export"],
                "visible": true,
                "risk": { "door": "two-way", "areas": ["list"], "rollback": "revert" },
                "decisions": [{
                    "question": "Which order?",
                    "options": [
                        { "id": "a", "label": "By name", "preview": "A to Z" },
                        { "id": "b", "label": "By date" },
                    ],
                    "recommended": "a",
                }],
                "plan": ["change the filter"],
                "relations": [{ "type": "blocked-by", "ticket": 4, "reason": "needs the list" }],
                "shape": "+ src/list.ts",
                "flow": "open, filter, read",
                "stateTable": [{ "step": "filter", "outcome": "done", "test": "filters rows" }],
            })]
        }
        ModuleKey::Build => vec![
            json!({
                "pr": 12, "headSha": "h1", "patchId": "p1", "handoff": "Read the pull request.",
                "selfCheck": [{ "criterion": "c1", "status": "met", "pointer": "src/list.ts" }],
                "addressed": ["f1"],
            }),
            json!({ "alreadyDone": { "by": "#3", "evidence": "merged there" } }),
        ],
        ModuleKey::Review => {
            vec![json!({ "headSha": "h1", "patchId": "p1", "findings": [finding] })]
        }
        ModuleKey::Verify => vec![json!({
            "headSha": "h1", "patchId": "p1", "verdict": "changes",
            "criteria": [{ "id": "c1", "status": "met", "proof": ["test list"] }],
            "findings": [finding],
            "changes": [{ "text": "the filter keeps rows", "tag": "visible" }],
            "walkthrough": ["open the list"],
            "notVerified": ["the export"],
            "outline": "+ src/list.ts",
        })],
    }
}

#[test]
fn hands_a_run_the_schema_its_result_is_read_by() {
    let mut probed = 0;
    for (_, key) in ModuleKey::WORDS.iter().copied() {
        let schema: Value = serde_json::from_str(key.result_schema()).unwrap();
        let mut walk = Walk {
            seen: BTreeSet::new(),
            probes: Vec::new(),
        };
        let mut wrong = Vec::new();
        for sample in samples(key) {
            assert_eq!(parse_result(key, &sample).err(), None, "{key} {sample}");
            walk.node(&schema, &sample, &[], "#");
            for probe in std::mem::take(&mut walk.probes) {
                let found = parse_result(key, &changed(&sample, &probe.path, probe.value.clone()))
                    .err()
                    .unwrap_or_default();
                let at = probe.path.join(".");
                let right = match probe.want {
                    Refused => !found.is_empty(),
                    Accepted => found.is_empty(),
                    Fine => found.iter().all(|problem| problem.path != at),
                };
                if !right {
                    wrong.push(format!(
                        "{key} {} at {at}: want {:?}, problems {found:?}",
                        probe.what, probe.want
                    ));
                }
                probed += 1;
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        let mut all = BTreeSet::new();
        nodes(&schema, "#", &mut all);
        assert_eq!(
            walk.seen, all,
            "{key}: the samples reach every part of the schema"
        );
    }
    assert!(probed > 300, "{probed} probes");
}
