use serde::Deserialize;
use serde_json::Value;

use super::facts::{FactsRound, FactsSimilar};
use crate::record::schema::RecordType;
use crate::stages::Problem;

/// The share of cases that must be right for the eval to pass.
pub const THRESHOLD: f64 = 0.8;

pub const REQUIRED_VARIABLES: [&str; 3] = [
    "BAUHERR_EVAL_GATEWAY_URL",
    "BAUHERR_EVAL_GATEWAY_KEY",
    "BAUHERR_EVAL_MODEL",
];

const CASES_JSON: &str = include_str!("eval_cases.json");

/// One issue and the outcome the Intake module must reach for it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EvalCase {
    pub name: String,
    pub expected: String,
    #[serde(rename = "type")]
    pub kind: RecordType,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub similar: Vec<FactsSimilar>,
    #[serde(default)]
    pub rounds: Vec<FactsRound>,
}

/// What the model reached for a case, and whether it needed a fix turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub actual: String,
    pub fix_turn: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub lines: Vec<String>,
    pub correct: usize,
    pub total: usize,
    pub passed: bool,
    pub fix_turns: usize,
}

/// The twelve cases, covering the six outcomes.
pub fn cases() -> Vec<EvalCase> {
    serde_json::from_str(CASES_JSON).unwrap_or_default()
}

/// Names the variables that are missing or empty.
pub fn assert_configured(variable: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    let missing: Vec<&str> = REQUIRED_VARIABLES
        .into_iter()
        .filter(|name| variable(name).is_none_or(|value| value.is_empty()))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "The Intake eval needs {}. Set them and run again.",
            missing.join(", ")
        ))
    }
}

/// How a result file reads: its outcome, or what is wrong with it.
pub type Check<'a> = &'a dyn Fn(&Value) -> Result<String, Vec<Problem>>;

/// The first read of a run's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Done(Asked),
    Fix(Vec<Problem>),
}

/// A result that is missing ends the case; an invalid one asks for a fix turn.
pub fn settle_first(written: Option<&Value>, check: Check<'_>) -> Settled {
    let Some(written) = written else {
        return Settled::Done(Asked {
            actual: "no result written".to_owned(),
            fix_turn: false,
        });
    };
    match check(written) {
        Ok(actual) => Settled::Done(Asked {
            actual,
            fix_turn: false,
        }),
        Err(problems) => Settled::Fix(problems),
    }
}

/// The case after its fix turn: `failure` is why the turn failed, `written` the result read after it.
pub fn settle_after_fix(failure: Option<&str>, written: Option<&Value>, check: Check<'_>) -> Asked {
    let actual = if let Some(failure) = failure {
        format!("run failed: {failure}")
    } else if let Some(written) = written {
        check(written).unwrap_or_else(|problems| {
            let first = problems.first();
            format!(
                "invalid result ({}: {})",
                first.map_or("", |p| p.path.as_str()),
                first.map_or("", |p| p.message.as_str())
            )
        })
    } else {
        "no result written".to_owned()
    };
    Asked {
        actual,
        fix_turn: true,
    }
}

fn as_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Runs every case through `ask` and scores the answers against the threshold.
pub fn evaluate(cases: &[EvalCase], mut ask: impl FnMut(&EvalCase) -> Asked) -> Evaluation {
    let mut lines = Vec::new();
    let mut correct = 0;
    let mut fix_turns = 0;
    for case in cases {
        let Asked { actual, fix_turn } = ask(case);
        fix_turns += usize::from(fix_turn);
        let ok = actual == case.expected;
        correct += usize::from(ok);
        lines.push(format!(
            "{}  {}: expected {}, actual {actual}",
            if ok { "PASS" } else { "FAIL" },
            case.name,
            case.expected
        ));
    }
    let share = if cases.is_empty() {
        0.0
    } else {
        as_f64(correct) / as_f64(cases.len())
    };
    lines.push(format!(
        "{correct} of {} correct, needs {}%",
        cases.len(),
        (THRESHOLD * 100.0).round()
    ));
    lines.push(format!("{fix_turns} needed a fix turn"));
    Evaluation {
        lines,
        correct,
        total: cases.len(),
        passed: share >= THRESHOLD,
        fix_turns,
    }
}
