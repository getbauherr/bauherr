use std::collections::BTreeMap;

pub type PathSets = BTreeMap<String, Vec<String>>;

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// One line per set, `name: glob, glob`, by name; a set without globs is `name:`.
#[must_use]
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

/// Reads the textarea of the path sets form. The error is the sentence to show under the field.
pub fn parse_path_sets(text: &str) -> Result<PathSets, String> {
    let mut out = PathSets::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (name, rest) = match line.split_once(':') {
            Some((name, rest)) => (name.trim(), Some(rest)),
            None => (line, None),
        };
        if !valid_name(name) {
            return Err(format!(
                "\"{name}\" is not a set name: use lowercase letters, digits and dashes, then a colon and the paths."
            ));
        }
        if out.contains_key(name) {
            return Err(format!("The set {name} is listed twice."));
        }
        let globs: Vec<String> = rest
            .into_iter()
            .flat_map(|rest| rest.split(','))
            .map(str::trim)
            .filter(|glob| !glob.is_empty())
            .map(str::to_owned)
            .collect();
        if globs
            .iter()
            .any(|glob| glob.chars().any(char::is_whitespace))
        {
            return Err(format!(
                "Paths of {name} must be separated by commas and contain no spaces."
            ));
        }
        out.insert(name.to_owned(), globs);
    }
    Ok(out)
}
