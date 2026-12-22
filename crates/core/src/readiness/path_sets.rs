use std::collections::BTreeMap;

use thiserror::Error;

use crate::limits::{is_js_space, js_trim};

/// Named sets of path globs, by set name.
pub type PathSets = BTreeMap<String, Vec<String>>;

/// A line of the path-set text that cannot be read, with the sentence the person sees.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PathSetError(pub String);

fn is_set_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// One `name: glob, glob` line per set, sorted by name.
pub fn format_path_sets(sets: &PathSets) -> String {
    sets.iter()
        .map(|(name, globs)| {
            if globs.is_empty() {
                format!("{name}:")
            } else {
                format!("{name}: {}", globs.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads the text `format_path_sets` writes; blank lines are skipped.
pub fn parse_path_sets(text: &str) -> Result<PathSets, PathSetError> {
    let mut out = PathSets::new();
    for line in text
        .split('\n')
        .map(js_trim)
        .filter(|line| !line.is_empty())
    {
        let colon = line.find(':');
        let name = js_trim(colon.map_or(line, |at| &line[..at]));
        if !is_set_name(name) {
            return Err(PathSetError(format!(
                "\"{name}\" is not a set name: use lowercase letters, digits and dashes, then a colon and the paths."
            )));
        }
        if out.contains_key(name) || name == "constructor" {
            return Err(PathSetError(format!("The set {name} is listed twice.")));
        }
        let globs: Vec<String> = colon.map_or_else(Vec::new, |at| {
            line[at + 1..]
                .split(',')
                .map(|glob| js_trim(glob).to_owned())
                .filter(|glob| !glob.is_empty())
                .collect()
        });
        if globs.iter().any(|glob| glob.contains(is_js_space)) {
            return Err(PathSetError(format!(
                "Paths of {name} must be separated by commas and contain no spaces."
            )));
        }
        out.insert(name.to_owned(), globs);
    }
    Ok(out)
}
