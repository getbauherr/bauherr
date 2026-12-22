use crate::limits::{is_js_space, utf16_prefix};
use crate::record::schema::TicketRecord;

const TITLE_UNITS: usize = 120;

/// The goal on one line cut at 120 UTF-16 units, or `Fix #<number>` while there is no goal.
pub fn pull_title(record: &TicketRecord) -> String {
    let goal = record
        .goal
        .split(is_js_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if goal.is_empty() {
        return format!("Fix #{}", record.source.number);
    }
    utf16_prefix(&goal, TITLE_UNITS).to_owned()
}

fn list(heading: &str, lines: impl Iterator<Item = String>) -> Vec<String> {
    let lines: Vec<String> = lines.map(|line| format!("- {line}")).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let mut out = vec![format!("## {heading}")];
    out.extend(lines);
    out.push(String::new());
    out
}

/// The pull request body: goal, acceptance criteria, what is out of scope, and the closing line.
pub fn pull_description(record: &TicketRecord) -> String {
    let mut lines = vec!["## Goal".to_owned(), record.goal.clone(), String::new()];
    lines.extend(list(
        "Acceptance criteria",
        record
            .criteria
            .iter()
            .map(|criterion| criterion.text.clone()),
    ));
    lines.extend(list("Out of scope", record.out_of_scope.iter().cloned()));
    lines.push(format!("Closes #{}", record.source.number));
    lines.join("\n")
}
