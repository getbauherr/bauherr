//! The pure edit of a Memory document: one change applied to its markdown.

use super::schema::{Decision, DocumentChange, Outcome, OutcomeChange};
use crate::limits::js_trim;

fn section_end(lines: &[String], heading: usize) -> usize {
    let end = lines
        .iter()
        .enumerate()
        .skip(heading + 1)
        .find(|(_, line)| line.starts_with("## "))
        .map_or(lines.len(), |(index, _)| index);
    let mut last = end;
    while last > heading + 1 && js_trim(&lines[last - 1]).is_empty() {
        last -= 1;
    }
    last
}

fn insert_into(mut lines: Vec<String>, change: &DocumentChange) -> Vec<String> {
    let title = format!("## {}", change.section);
    match lines.iter().position(|line| js_trim(line) == title) {
        None => {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push(title);
            lines.push(change.add.clone());
        }
        Some(heading) => {
            let at = section_end(&lines, heading);
            lines.insert(at, change.add.clone());
        }
    }
    lines
}

/// The document with one change applied: the line it removes is replaced, else the text goes
/// to the end of its section, which is created when the document lacks it.
pub fn apply_change(body: &str, change: &DocumentChange) -> String {
    let mut lines: Vec<String> = if body.is_empty() {
        Vec::new()
    } else {
        body.trim_end_matches('\n')
            .split('\n')
            .map(str::to_owned)
            .collect()
    };
    let target = change.remove.as_deref().and_then(|remove| {
        lines
            .iter()
            .position(|line| js_trim(line) == js_trim(remove))
    });
    let next = match target {
        Some(index) => {
            lines[index].clone_from(&change.add);
            lines
        }
        None => insert_into(lines, change),
    };
    format!("{}\n", next.join("\n"))
}

/// The document with every kept change applied, in order.
pub fn apply_kept(base: &str, changes: &[OutcomeChange]) -> String {
    changes
        .iter()
        .filter(|change| change.decision == Decision::Keep)
        .fold(base.to_owned(), |body, change| {
            apply_change(&body, &change.change())
        })
}

/// How many changes and tickets nobody has decided yet.
pub fn undecided_count(outcome: &Outcome) -> usize {
    let changes = outcome
        .documents
        .iter()
        .flat_map(|document| &document.changes)
        .filter(|change| change.decision == Decision::Undecided)
        .count();
    let tickets = outcome
        .tickets
        .iter()
        .filter(|ticket| ticket.decision == Decision::Undecided)
        .count();
    changes + tickets
}
