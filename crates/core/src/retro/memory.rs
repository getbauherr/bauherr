//! The Memory documents' vocabulary: scopes, stages, the `##` sections and their lookup.

use std::collections::HashMap;

use crate::events::Stage;
use crate::lifecycle::Role;
use crate::limits::is_js_space;
use crate::limits::js_trim;
use crate::limits::read::words;

words! {
    pub enum DocumentScope {
        Factory = "factory",
        Workspace = "workspace",
        Product = "product",
    }
}

pub const DOCUMENT_SCOPES: [DocumentScope; 3] = [
    DocumentScope::Factory,
    DocumentScope::Workspace,
    DocumentScope::Product,
];

words! {
    pub enum MemoryStage {
        Brief = "brief",
        Build = "build",
        Review = "review",
        Verify = "verify",
    }
}

words! {
    pub enum Section {
        AllStages = "All stages",
        Brief = "Brief",
        Build = "Build",
        Review = "Review",
        Verify = "Verify",
    }
}

pub const SECTIONS: [Section; 5] = [
    Section::AllStages,
    Section::Brief,
    Section::Build,
    Section::Review,
    Section::Verify,
];

impl MemoryStage {
    /// The section that holds this stage's rules.
    pub const fn section(self) -> Section {
        match self {
            Self::Brief => Section::Brief,
            Self::Build => Section::Build,
            Self::Review => Section::Review,
            Self::Verify => Section::Verify,
        }
    }
}

/// The Memory stage a run of this stage and role reads: a reviewer in verify reads Review.
pub fn run_stage_of(stage: Stage, role: Role) -> Option<MemoryStage> {
    match (stage, role) {
        (Stage::Verify, Role::Reviewer) => Some(MemoryStage::Review),
        (Stage::Brief, _) => Some(MemoryStage::Brief),
        (Stage::Build, _) => Some(MemoryStage::Build),
        (Stage::Verify, _) => Some(MemoryStage::Verify),
        _ => None,
    }
}

/// The section name of a line like `## Build  `, or `None` when the line is not a heading;
/// a heading that names no section reads as an empty name.
fn heading_of(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("## ")?;
    if rest.is_empty() {
        return None;
    }
    let name = rest.trim_end_matches(is_js_space);
    if name.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some(name)
}

/// The text under each known `##` heading, trimmed; lines under an unknown heading are skipped.
pub fn sections_of(body: &str) -> HashMap<Section, String> {
    let mut lines: HashMap<Section, Vec<&str>> = HashMap::new();
    let mut current: Option<Section> = None;
    for line in body.split('\n') {
        if let Some(name) = heading_of(line) {
            current = Section::from_word(name);
            if let Some(section) = current {
                lines.entry(section).or_default();
            }
        } else if let Some(section) = current {
            lines.entry(section).or_default().push(line);
        }
    }
    lines
        .into_iter()
        .map(|(section, text)| (section, js_trim(&text.join("\n")).to_owned()))
        .collect()
}

/// The parts of a document a run of this stage gets: "All stages" and the stage's own section.
pub fn parts_for(body: &str, stage: MemoryStage) -> String {
    let sections = sections_of(body);
    [Section::AllStages, stage.section()]
        .iter()
        .filter_map(|section| sections.get(section).filter(|text| !text.is_empty()))
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n")
}
