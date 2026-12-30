//! Failed runs and merges as the owner reads them.

use std::sync::LazyLock;

use fancy_regex::Regex;
use serde::Serialize;
use ts_rs::TS;

use crate::events::{AppEvent, Stage};
use crate::limits::js_trim;
use crate::runs::pattern;

const MERGE_RUN: &str = "merge";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FailureView {
    pub stage: Stage,
    pub run_id: String,
    pub reason: String,
}

static FORGE_ERROR: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"^(GitHub|GitLab) [A-Z]+ \S+ -> [0-9]+: ([\s\S]*)$"));
static MESSAGE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#""message"\s*:\s*"((?:[^"\\]|\\.)*)""#));
static LINK: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\s*https?://\S+"));

fn forge_error(reason: &str) -> Option<(String, String)> {
    let captures = FORGE_ERROR.as_ref()?.captures(reason).ok().flatten()?;
    Some((
        captures.get(1)?.as_str().to_owned(),
        captures.get(2)?.as_str().to_owned(),
    ))
}

/// The last `count` failed or expired runs of the ticket, oldest first.
pub fn failures_of(events: &[AppEvent], count: usize) -> Vec<FailureView> {
    if count == 0 {
        return Vec::new();
    }
    let all: Vec<FailureView> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::RunFailed {
                stage,
                run_id,
                reason,
            }
            | AppEvent::RunExpired {
                stage,
                run_id,
                reason,
            } => Some(FailureView {
                stage: *stage,
                run_id: run_id.clone(),
                reason: reason.clone(),
            }),
            _ => None,
        })
        .collect();
    let from = all.len().saturating_sub(count);
    all[from..].to_vec()
}

pub fn is_merge(failure: &FailureView) -> bool {
    failure.run_id == MERGE_RUN
}

fn message_of(body: &str) -> Option<String> {
    let quoted = MESSAGE
        .as_ref()?
        .captures(body)
        .ok()
        .flatten()?
        .get(1)?
        .as_str()
        .to_owned();
    Some(serde_json::from_str::<String>(&format!("\"{quoted}\"")).unwrap_or(quoted))
}

/// `GitHub` or `GitLab` when the reason is an error the forge answered.
pub fn forge_of(failure: &FailureView) -> Option<String> {
    forge_error(&failure.reason).map(|(forge, _)| forge)
}

/// The reason as a sentence without JSON or links; a forge error reads `GitHub said: "...."`.
pub fn plain_reason(failure: &FailureView) -> String {
    let forge = forge_error(&failure.reason);
    let message = forge.as_ref().and_then(|(_, body)| message_of(body));
    let text = message.as_deref().unwrap_or(&failure.reason);
    let stripped = LINK.as_ref().map_or_else(
        || text.to_owned(),
        |link| link.replace_all(text, "").into_owned(),
    );
    let clean = js_trim(&stripped);
    let sentence = if clean.ends_with(['.', '!', '?']) {
        clean.to_owned()
    } else {
        format!("{clean}.")
    };
    match forge {
        Some((name, _)) => format!("{name} said: \"{sentence}\""),
        None => sentence,
    }
}

fn times(count: usize) -> String {
    match count {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        other => format!("{other} times"),
    }
}

/// The question to the owner when every failure is the merge.
pub fn failure_summary(failures: &[FailureView]) -> Option<String> {
    let first = failures.first().filter(|failure| is_merge(failure))?;
    if !failures.iter().all(is_merge) {
        return None;
    }
    let place = forge_of(first).map_or_else(String::new, |forge| format!(" on {forge}"));
    Some(format!(
        "The merge{place} failed {} in a row. What should the factory do?",
        times(failures.len())
    ))
}
