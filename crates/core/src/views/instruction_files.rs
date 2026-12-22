//! Repository files that instruct agents, and whether an agent gets them.

use serde::Serialize;
use ts_rs::TS;

use crate::limits::read::words;

use super::ts::ts_words;

/// The longest AGENTS.md the factory hands over whole.
pub const AGENTS_FILE_MAX: i64 = 12_000;
pub const LONG_FILE_LINES: i64 = 200;

words! {
    pub enum Executor {
        Runner = "runner",
        Session = "session",
    }
}

words! {
    pub enum Reach {
        Handed = "handed",
        Session = "session",
        NotLoaded = "not-loaded",
    }
}

words! {
    pub enum Warning {
        Long = "long",
        Cut = "cut",
    }
}

ts_words!(Reach, Warning);

pub const fn reach_label(reach: Reach) -> &'static str {
    match reach {
        Reach::Handed => "Handed by the factory",
        Reach::Session => "Loaded by the agent's own session",
        Reach::NotLoaded => "Not loaded",
    }
}

pub const fn warning_label(warning: Warning) -> &'static str {
    match warning {
        Warning::Long => "Over 200 lines",
        Warning::Cut => "Cut off before the agent sees it",
    }
}

fn session_loaded(path: &str) -> bool {
    let rest = |prefix: &str| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty())
    };
    path == "CLAUDE.md"
        || path.ends_with("/CLAUDE.md")
        || rest(".ai/rules/")
        || rest(".claude/skills/")
        || rest(".claude/agents/")
}

/// How an agent comes by the file: handed over (root AGENTS.md), loaded by a session, or not at all.
pub fn reach_of(path: &str, executor: Executor) -> Reach {
    if path == "AGENTS.md" {
        Reach::Handed
    } else if executor == Executor::Runner || !session_loaded(path) {
        Reach::NotLoaded
    } else {
        Reach::Session
    }
}

pub fn warnings_of(path: &str, lines: i64, chars: i64) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if lines > LONG_FILE_LINES {
        warnings.push(Warning::Long);
    }
    if path == "AGENTS.md" && chars > AGENTS_FILE_MAX {
        warnings.push(Warning::Cut);
    }
    warnings
}

/// A stored file row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub repo: String,
    pub path: String,
    pub lines: i64,
    pub chars: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct InstructionFileRow {
    pub repo: String,
    pub path: String,
    pub lines: i64,
    pub reach: Reach,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InstructionFilesView {
    pub read: bool,
    pub multi_repo: bool,
    pub files: Vec<InstructionFileRow>,
}

/// The files sorted by repository then path, with how each reaches an agent; `read` is whether the repository was read.
pub fn instruction_files_view(
    executor: Executor,
    read: bool,
    rows: &[FileRow],
) -> InstructionFilesView {
    let mut files: Vec<InstructionFileRow> = rows
        .iter()
        .map(|row| InstructionFileRow {
            repo: row.repo.clone(),
            path: row.path.clone(),
            lines: row.lines,
            reach: reach_of(&row.path, executor),
            warnings: warnings_of(&row.path, row.lines, row.chars),
        })
        .collect();
    files.sort_by(|a, b| {
        a.repo
            .encode_utf16()
            .cmp(b.repo.encode_utf16())
            .then_with(|| a.path.encode_utf16().cmp(b.path.encode_utf16()))
    });
    let repos: std::collections::BTreeSet<&str> =
        files.iter().map(|file| file.repo.as_str()).collect();
    InstructionFilesView {
        read,
        multi_repo: repos.len() > 1,
        files,
    }
}

/// What the view shows for a product that does not exist.
pub const fn unknown_product() -> InstructionFilesView {
    InstructionFilesView {
        read: false,
        multi_repo: false,
        files: Vec::new(),
    }
}
