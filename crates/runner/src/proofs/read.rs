use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{BODY_MAX, MAX_ENTRIES, NO_GATEWAY, PROOFS_FILE};
use crate::clone::WORK_DIR;
use crate::guards::{Decision, egress_guard};
use crate::server::Problem;
use crate::workdir::read_agent_file;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Command(String),
    Text(String),
    Url(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) reference: String,
    pub(super) criterion: String,
    pub(super) kind: Kind,
}

fn problem(path: &str, message: &str) -> Problem {
    Problem {
        path: format!("{PROOFS_FILE}{path}"),
        message: message.to_owned(),
    }
}

fn looks_like_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        && !rest.is_empty()
        && !text.contains(char::is_whitespace)
}

fn string_field(
    object: &Map<String, Value>,
    name: &str,
    trim: bool,
    path: &str,
    problems: &mut Vec<Problem>,
) -> Option<String> {
    let at = format!("{path}.{name}");
    match object.get(name) {
        Some(Value::String(text)) => Some(if trim {
            text.trim().to_owned()
        } else {
            text.clone()
        }),
        other => {
            let got = other.map_or("undefined", kind_name);
            problems.push(problem(
                &at,
                &format!("Invalid input: expected string, received {got}"),
            ));
            None
        }
    }
}

fn kind_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn bounded(
    text: Option<String>,
    min: usize,
    max: usize,
    path: &str,
    problems: &mut Vec<Problem>,
) -> Option<String> {
    let text = text?;
    let length = text.chars().count();
    if length < min {
        problems.push(problem(
            path,
            &format!("Too small: expected string to have >={min} characters"),
        ));
        return None;
    }
    if length > max {
        problems.push(problem(
            path,
            &format!("Too big: expected string to have <={max} characters"),
        ));
        return None;
    }
    Some(text)
}

fn entry(index: usize, value: &Value, problems: &mut Vec<Problem>) -> Option<Entry> {
    let path = format!(".{index}");
    let Value::Object(object) = value else {
        problems.push(problem(
            &path,
            &format!(
                "Invalid input: expected object, received {}",
                kind_name(value)
            ),
        ));
        return None;
    };
    let kind = object.get("kind").and_then(Value::as_str);
    let allowed: &[&str] = match kind {
        Some("command") => &["ref", "criterion", "kind", "command"],
        Some("text") => &["ref", "criterion", "kind", "body"],
        Some("url") => &["ref", "criterion", "kind", "url"],
        _ => {
            problems.push(problem(&format!("{path}.kind"), "Invalid input"));
            return None;
        }
    };
    let before = problems.len();
    let reference = string_field(object, "ref", true, &path, problems);
    let reference = bounded(reference, 1, usize::MAX, &format!("{path}.ref"), problems);
    let criterion = string_field(object, "criterion", true, &path, problems);
    let criterion = bounded(
        criterion,
        1,
        usize::MAX,
        &format!("{path}.criterion"),
        problems,
    );
    let proof = match kind {
        Some("command") => {
            let text = string_field(object, "command", true, &path, problems);
            bounded(text, 1, 2000, &format!("{path}.command"), problems).map(Kind::Command)
        }
        Some("text") => {
            let text = string_field(object, "body", false, &path, problems);
            bounded(text, 1, BODY_MAX, &format!("{path}.body"), problems).map(Kind::Text)
        }
        _ => {
            let text = string_field(object, "url", false, &path, problems);
            let text = text.filter(|u| {
                let ok = looks_like_url(u);
                if !ok {
                    problems.push(problem(&format!("{path}.url"), "Invalid URL"));
                }
                ok
            });
            bounded(text, 1, 2000, &format!("{path}.url"), problems).map(Kind::Url)
        }
    };
    let unknown: Vec<&String> = object
        .keys()
        .filter(|k| !allowed.contains(&k.as_str()))
        .collect();
    if !unknown.is_empty() {
        let names = unknown
            .iter()
            .map(|k| format!("\"{k}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let word = if unknown.len() == 1 { "key" } else { "keys" };
        problems.push(problem(&path, &format!("Unrecognized {word}: {names}")));
    }
    if problems.len() > before {
        return None;
    }
    Some(Entry {
        reference: reference?,
        criterion: criterion?,
        kind: proof?,
    })
}

pub(super) enum Read {
    Entries(Vec<Entry>),
    Problems(Vec<Problem>),
}

pub(super) async fn read_entries(dir: &std::path::Path) -> Option<Read> {
    let text = read_agent_file(&dir.join(WORK_DIR).join(PROOFS_FILE)).await?;
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return Some(Read::Problems(vec![problem(
            "",
            "is not valid JSON: write an array of proofs.",
        )]));
    };
    let Value::Array(items) = parsed else {
        let message = format!(
            "Invalid input: expected array, received {}",
            kind_name(&parsed)
        );
        return Some(Read::Problems(vec![problem("", &message)]));
    };
    let mut problems = Vec::new();
    if items.len() > MAX_ENTRIES {
        problems.push(problem(
            "",
            &format!("Too big: expected array to have <={MAX_ENTRIES} items"),
        ));
    }
    let entries: Vec<Option<Entry>> = items
        .iter()
        .enumerate()
        .map(|(i, item)| entry(i, item, &mut problems))
        .collect();
    if problems.is_empty() {
        Some(Read::Entries(entries.into_iter().flatten().collect()))
    } else {
        Some(Read::Problems(problems))
    }
}

pub(super) fn refusals(entries: &[Entry], criteria: &[String]) -> Vec<Problem> {
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        let path = format!(".{index}");
        let duplicate = !seen.insert(item.reference.as_str());
        if let Kind::Command(command) = &item.kind
            && let Decision::Deny(reason) = egress_guard("Bash", Some(command), NO_GATEWAY)
        {
            problems.push(problem(
                &format!("{path}.command"),
                &format!("{reason}: a proof command runs offline."),
            ));
        }
        if !criteria.contains(&item.criterion) {
            let message = format!(
                "the record has no criterion {}: use an id from the record.",
                item.criterion
            );
            problems.push(problem(&format!("{path}.criterion"), &message));
        }
        if duplicate {
            let message = format!(
                "ref {} is used twice: give every proof its own ref.",
                item.reference
            );
            problems.push(problem(&format!("{path}.ref"), &message));
        }
    }
    problems
}
