use super::{BriefResult, Problem};
use crate::limits::is_js_space;
use crate::record::schema::{StateOutcome, StateRow};

pub const NO_MOCKUP: &str = "A user will see this change, but the run attached no mockup: \
    attach one per changed screen with attach_proof (kind mockup), then submit again.";

pub const NO_SHAPE: &str = "The Brief has no shape view: add `shape`, a diff of the tree that changes most with real names, \
    one line each, + for added and - for removed (files, components, calls, state or schema), then submit again.";

pub const UNKNOWN_TICKET: &str =
    "is not another ticket of this repository: use a real ticket number or drop the relation.";

pub const HOME_PATH: &str = "is an absolute ~/ path, which no builder can open: link the design by its path under docs/design/mockups/.";

/// A state table names a test for every outcome of every step, and no test twice.
pub fn state_table_problems(rows: &[StateRow]) -> Vec<Problem> {
    let refusal = |path: String, message: String| Problem {
        path,
        message: format!("State table: {message}"),
    };
    let mut problems = Vec::new();
    let mut steps: Vec<&str> = Vec::new();
    for row in rows {
        if !steps.contains(&row.step.as_str()) {
            steps.push(&row.step);
        }
    }
    for step in steps {
        let has = |outcome: StateOutcome| {
            rows.iter()
                .any(|row| row.step == step && row.outcome == outcome)
        };
        let missing: Vec<&str> = StateOutcome::WORDS
            .iter()
            .filter(|(_, outcome)| !has(*outcome))
            .map(|(word, _)| *word)
            .collect();
        if !missing.is_empty() {
            let message = format!(
                "step \"{step}\" has no row for {}: add one row each.",
                missing.join(", ")
            );
            problems.push(refusal("stateTable".to_owned(), message));
        }
    }
    for (index, row) in rows.iter().enumerate() {
        if rows[..index].iter().any(|earlier| earlier.test == row.test) {
            let message = format!("\"{}\" serves two rows: name one test per row.", row.test);
            problems.push(refusal(format!("stateTable.{index}.test"), message));
        }
    }
    problems
}

fn has_changed_line(shape: &str) -> bool {
    shape
        .split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .any(|line| line.starts_with(['+', '-']))
}

fn names_home_path(text: &str) -> bool {
    let opens = |before: Option<char>| {
        before.is_none_or(|c| is_js_space(c) || matches!(c, '(' | '`' | '\'' | '"'))
    };
    text.match_indices("~/")
        .any(|(at, _)| opens(text[..at].chars().next_back()))
}

/// What a Brief result lacks before the store is asked: a shape view, openable paths, a whole state table.
pub fn brief_problems(result: &BriefResult) -> Vec<Problem> {
    let mut problems = Vec::new();
    if !has_changed_line(&result.shape) {
        problems.push(Problem {
            path: "shape".to_owned(),
            message: NO_SHAPE.to_owned(),
        });
    }
    let criteria = result
        .criteria
        .iter()
        .flat_map(|criterion| [&criterion.text, &criterion.verify.how]);
    let mut texts = [&result.goal, &result.shape]
        .into_iter()
        .chain(&result.constraints)
        .chain(&result.out_of_scope)
        .chain(&result.plan)
        .chain(criteria);
    if texts.any(|text| names_home_path(text)) {
        problems.push(Problem {
            path: "constraints".to_owned(),
            message: HOME_PATH.to_owned(),
        });
    }
    problems.extend(state_table_problems(&result.state_table));
    problems
}
