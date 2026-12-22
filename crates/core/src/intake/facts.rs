use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use fancy_regex::Regex;
use serde::Serialize;

use crate::limits::{is_js_space, js_trim};
use crate::record::schema::RecordType;
use crate::stages::Question;

pub const SIMILAR_LIMIT: usize = 5;
pub const QUESTIONS_HEADING_PREFIX: &str = "Questions, round ";

const SPACE: &str =
    "[\\t-\\r \\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000\\ufeff]";
const ANY: &str = "[^\\n\\r\\u2028\\u2029]";

static HEADING: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(&format!("^#{{1,6}}{SPACE}*({ANY}+?){SPACE}*#*$")).ok());
static LABEL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(
        "^(?:[-*]{SPACE}*)?\\**([^:*\\n]{{2,40}}?)\\**{SPACE}*:{SPACE}*\\**{SPACE}*({ANY}*)$"
    ))
    .ok()
});

/// The section names a Ticket body must have, lower case, per type.
pub const fn required_fields(kind: RecordType) -> &'static [&'static str] {
    match kind {
        RecordType::Bug => &[
            "what happened",
            "what was expected",
            "steps to reproduce",
            "where",
        ],
        RecordType::Change => &["who needs it", "what", "why"],
        RecordType::Question | RecordType::Chore => &[],
    }
}

fn capture(pattern: &LazyLock<Option<Regex>>, line: &str, group: usize) -> Option<String> {
    let found = pattern.as_ref()?.captures(line).ok().flatten()?;
    found.get(group).map(|text| text.as_str().to_owned())
}

fn set(sections: &mut Vec<(String, String)>, name: &str, text: String) {
    match sections.iter_mut().find(|(known, _)| known == name) {
        Some(section) => section.1 = text,
        None => sections.push((name.to_owned(), text)),
    }
}

/// The sections of an issue body, in order: `#` headings with the text below them and `Label: value` lines.
pub fn sections_of(body: &str) -> Vec<(String, String)> {
    let mut sections = Vec::new();
    let mut current: Option<String> = None;
    for line in body.split('\n') {
        let line_trimmed = js_trim(line);
        if let Some(name) = capture(&HEADING, line_trimmed, 1) {
            let name = name.to_lowercase();
            set(&mut sections, &name, String::new());
            current = Some(name);
        } else if let Some(name) = capture(&LABEL, line_trimmed, 1) {
            let value = capture(&LABEL, line_trimmed, 2).unwrap_or_default();
            set(&mut sections, js_trim(&name.to_lowercase()), value);
            current = None;
        } else if let Some(name) = &current {
            let before = sections
                .iter()
                .find(|(known, _)| known == name)
                .map_or("", |(_, text)| text.as_str());
            let text = js_trim(&format!("{before}\n{line}")).to_owned();
            set(&mut sections, name, text);
        }
    }
    sections
}

fn is_empty_answer(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let bare = lower.strip_prefix('_').unwrap_or(&lower);
    bare.strip_suffix('_').unwrap_or(bare) == "no response"
}

/// The required fields of the type that the body does not fill.
pub fn missing_fields(kind: RecordType, body: &str) -> Vec<String> {
    let sections = sections_of(body);
    required_fields(kind)
        .iter()
        .filter(|field| {
            !sections.iter().any(|(name, text)| {
                let text = js_trim(text);
                name.contains(*field) && !text.is_empty() && !is_empty_answer(text)
            })
        })
        .map(|field| (*field).to_owned())
        .collect()
}

pub fn questions_heading(round: i64) -> String {
    format!("{QUESTIONS_HEADING_PREFIX}{round}")
}

/// The round number of a questions comment, or `None` when the text is not one.
pub fn questions_round(text: &str) -> Option<i64> {
    let digits: String = text
        .strip_prefix(QUESTIONS_HEADING_PREFIX)?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then(|| digits.parse().unwrap_or(i64::MAX))
}

/// The comment that asks the reporter for what is missing.
pub fn questions_body(round: i64, questions: &[Question]) -> String {
    let asked = questions
        .iter()
        .enumerate()
        .map(|(index, q)| format!("{}. {}\n   Suggested: {}", index + 1, q.text, q.suggested));
    let mut parts = vec![questions_heading(round)];
    parts.extend(asked);
    parts.push(
        "Answer \"yes\" to accept every suggestion, or reply with a number and your answer."
            .to_owned(),
    );
    parts.join("\n\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactsComment {
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactsSimilar {
    pub number: i64,
    pub title: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactsRound {
    pub round: i64,
    pub questions: String,
    pub replies: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntakeFacts {
    pub missing: Vec<String>,
    pub similar: Vec<FactsSimilar>,
    pub rounds: Vec<FactsRound>,
}

pub struct FactsInput<'a> {
    pub kind: RecordType,
    pub body: &'a str,
    pub reporter: &'a str,
    pub comments: &'a [FactsComment],
    pub similar: Vec<FactsSimilar>,
    pub disclosure: &'a str,
}

fn factory_text<'a>(comment: &'a FactsComment, disclosure: &str) -> Option<&'a str> {
    comment
        .body
        .trim_start_matches(is_js_space)
        .strip_prefix(disclosure)
        .map(js_trim)
}

/// The rounds of questions the factory asked and the replies of the reporter between them.
pub fn rounds_of(reporter: &str, comments: &[FactsComment], disclosure: &str) -> Vec<FactsRound> {
    let mut ordered: Vec<&FactsComment> = comments.iter().collect();
    ordered.sort_by_key(|comment| comment.created_at);
    let asked: Vec<(&FactsComment, &str)> = ordered
        .iter()
        .filter_map(|comment| {
            factory_text(comment, disclosure)
                .filter(|text| questions_round(text).is_some())
                .map(|text| (*comment, text))
        })
        .collect();
    asked
        .iter()
        .enumerate()
        .map(|(index, (comment, text))| {
            let until = asked.get(index + 1).map(|(next, _)| next.created_at);
            let replies = ordered
                .iter()
                .filter(|c| {
                    c.author == reporter
                        && factory_text(c, disclosure).is_none()
                        && c.created_at > comment.created_at
                        && until.is_none_or(|until| c.created_at < until)
                })
                .map(|c| c.body.clone())
                .collect();
            FactsRound {
                round: questions_round(text)
                    .unwrap_or_else(|| i64::try_from(index + 1).unwrap_or(i64::MAX)),
                questions: (*text).to_owned(),
                replies,
            }
        })
        .collect()
}

pub fn intake_facts(input: FactsInput<'_>) -> IntakeFacts {
    IntakeFacts {
        missing: missing_fields(input.kind, input.body),
        similar: input.similar.into_iter().take(SIMILAR_LIMIT).collect(),
        rounds: rounds_of(input.reporter, input.comments, input.disclosure),
    }
}
