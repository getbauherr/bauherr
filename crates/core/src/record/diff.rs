//! The shape view of a Brief as diff lines, and how far the built outline drifted from it.

use serde::Serialize;
use ts_rs::TS;

use crate::limits::js_trim;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub enum DiffMark {
    #[serde(rename = "+")]
    Added,
    #[serde(rename = "-")]
    Removed,
    #[serde(rename = " ")]
    Same,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DiffLine {
    pub mark: DiffMark,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DriftLine {
    pub mark: DiffMark,
    pub text: String,
    pub in_plan: bool,
}

pub fn diff_lines(source: &str) -> Vec<DiffLine> {
    let line = |line: &str| match line.strip_prefix('+').map(|text| (DiffMark::Added, text)) {
        Some((mark, text)) => DiffLine {
            mark,
            text: text.to_owned(),
        },
        None => match line.strip_prefix('-') {
            Some(text) => DiffLine {
                mark: DiffMark::Removed,
                text: text.to_owned(),
            },
            None => DiffLine {
                mark: DiffMark::Same,
                text: line.to_owned(),
            },
        },
    };
    source
        .split('\n')
        .filter(|text| !js_trim(text).is_empty())
        .map(line)
        .collect()
}

fn key_of(line: &DiffLine) -> (DiffMark, &str) {
    (line.mark, js_trim(&line.text))
}

/// The outline's lines, each marked whether the Brief's shape planned it; unchanged lines always are.
pub fn drift_of(shape: &str, outline: &str) -> Vec<DriftLine> {
    let planned = diff_lines(shape);
    let in_plan = |line: &DiffLine| {
        line.mark == DiffMark::Same || planned.iter().any(|plan| key_of(plan) == key_of(line))
    };
    diff_lines(outline)
        .into_iter()
        .map(|line| DriftLine {
            in_plan: in_plan(&line),
            mark: line.mark,
            text: line.text,
        })
        .collect()
}
