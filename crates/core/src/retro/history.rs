//! The facts about tickets and repositories that the opening turn carries.

use serde_json::Value;

use crate::limits::utf16_prefix;

pub const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
pub const FILE_LIMIT: usize = 4000;
pub const NOTE_LIMIT: usize = 300;

/// The events whose notes the Retro reads.
pub const NOTE_KINDS: [&str; 7] = [
    "result.sent-back",
    "verify.changes",
    "question.asked",
    "question.answered",
    "run.failed",
    "owner.note",
    "brief.changes-requested",
];

/// The words of an event: its `note`, `reason`, `text` and `option` joined, cut to 300 units.
pub fn note_of(data: &Value) -> String {
    let Some(fields) = data.as_object() else {
        return String::new();
    };
    let joined = ["note", "reason", "text", "option"]
        .iter()
        .filter_map(|key| fields.get(*key)?.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    utf16_prefix(&joined, NOTE_LIMIT).to_owned()
}

/// A repository file as the opening turn carries it: cut to 4000 units.
pub fn file_excerpt(content: &str) -> &str {
    utf16_prefix(content, FILE_LIMIT)
}
