use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use fancy_regex::{Regex, escape};

use super::{CliError, Result, io};

/// One problem found in a pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: PathBuf,
    pub line: usize,
    pub msg: String,
}

/// Per file kind: path pattern, name, max lines, max bytes.
const CAPS: [(&str, &str, usize, usize); 4] = [
    (r"^(stacks/[^/]+/)?roles/.+\.md$", "role profile", 40, 3000),
    (r"^(stacks/[^/]+/)?rules/.+\.md$", "rule", 60, 4000),
    (r"^(stacks/[^/]+/)?skills/.+\.md$", "skill file", 100, 6000),
    (r"^(stacks/[^/]+/)?templates/.+\.md$", "template", 70, 4000),
];

/// The one list of stack and language names the core layer must not name; `stacks/` may. `Rust` is not on it: it
/// is the factory's own language, and the list names the stacks of the customer repository.
pub const STACK_TERMS: [&str; 18] = [
    "TypeScript",
    "JavaScript",
    "React",
    "Next.js",
    "Vue",
    "Angular",
    "Svelte",
    "Node.js",
    "Laravel",
    "PHP",
    "Python",
    "Django",
    "Rails",
    "Ruby",
    "Java",
    "Kotlin",
    "Swift",
    "Golang",
];

const PACK_PATH: &str = r"(?<![A-Za-z0-9_/.<>-])((?:rules|skills|hooks|templates|roles|presets|stacks)/[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*)";
const LINK: &str = r"\]\((\.{1,2}/[^)#\s]+)";

fn regex(pattern: &str) -> Result<Regex> {
    Regex::new(pattern)
        .map_err(|error| CliError::Message(format!("bad lint pattern {pattern}: {error}")))
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(io("read the pack"))? {
        let entry = entry.map_err(io("read the pack"))?;
        let kind = entry.file_type().map_err(io("read the pack"))?;
        let path = entry.path();
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else if kind.is_file() {
            let name = path.to_string_lossy();
            if [".md", ".yaml", ".yml", ".ts", ".sh"]
                .iter()
                .any(|ext| name.ends_with(ext))
            {
                let relative = path.strip_prefix(root).unwrap_or(&path);
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(())
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Avoid terms of two or more words and without a qualifier; single words are everyday English and stay with the
/// reviewer.
pub fn avoid_terms(context: &str) -> Result<Vec<String>> {
    let comma = regex(r",(?![^(]*\))")?;
    let mut terms = Vec::new();
    for line in context.split('\n').filter(|l| l.starts_with("_Avoid_:")) {
        let list = &line[8..];
        let mut start = 0;
        let mut parts = Vec::new();
        for found in comma.find_iter(list) {
            let found = found.map_err(|error| CliError::Message(error.to_string()))?;
            parts.push(&list[start..found.start()]);
            start = found.end();
        }
        parts.push(&list[start..]);
        terms.extend(
            parts
                .into_iter()
                .map(str::trim)
                .filter(|term| !term.contains('(') && term.chars().any(char::is_whitespace))
                .map(str::to_owned),
        );
    }
    Ok(terms)
}

struct Collector(Vec<(String, usize, String)>);

impl Collector {
    fn add(&mut self, file: &str, line: usize, msg: String) {
        self.0.push((file.to_owned(), line, msg));
    }
}

fn matches(re: &Regex, text: &str) -> Result<Vec<Vec<String>>> {
    let mut all = Vec::new();
    for captures in re.captures_iter(text) {
        let captures = captures.map_err(|error| CliError::Message(error.to_string()))?;
        all.push(
            captures
                .iter()
                .map(|group| group.map_or_else(String::new, |m| m.as_str().to_owned()))
                .collect(),
        );
    }
    Ok(all)
}

fn is_match(re: &Regex, text: &str) -> Result<bool> {
    re.is_match(text)
        .map_err(|error| CliError::Message(error.to_string()))
}

/// Checks a pack folder against its size caps, cited paths, the glossary's Avoid terms and the stack names.
pub fn lint_pack(pack_dir: &Path, context_file: &Path) -> Result<Vec<Finding>> {
    let mut files = Vec::new();
    walk(pack_dir, pack_dir, &mut files)?;
    files.sort();
    let mut text = BTreeMap::new();
    for file in &files {
        text.insert(
            file.clone(),
            fs::read_to_string(pack_dir.join(file)).map_err(io("read a pack file"))?,
        );
    }
    let context = fs::read_to_string(context_file)
        .ok()
        .filter(|text| !text.is_empty());
    let mut out = Collector(Vec::new());

    for file in &files {
        let body = &text[file];
        for (pattern, kind, max_lines, max_bytes) in CAPS {
            if !is_match(&regex(pattern)?, file)? {
                continue;
            }
            let lines = body.strip_suffix('\n').unwrap_or(body).split('\n').count();
            if lines > max_lines {
                out.add(file, max_lines + 1, format!("The {kind} has {lines} lines; the cap for a {kind} is {max_lines}. Split it or cut it."));
            }
            if body.len() > max_bytes {
                out.add(file, 1, format!("The {kind} is {} bytes; the cap for a {kind} is {max_bytes}. Split it or cut it.", body.len()));
            }
            break;
        }
    }

    let pack_path = regex(PACK_PATH)?;
    let link = regex(LINK)?;
    let root = normalize(pack_dir);
    for file in files
        .iter()
        .filter(|f| [".md", ".yaml", ".yml"].iter().any(|e| f.ends_with(e)))
    {
        for (index, line) in text[file].split('\n').enumerate() {
            for found in matches(&pack_path, line)? {
                let cited = found[1].trim_end_matches(['.', '-']);
                if !pack_dir.join(cited).exists() {
                    out.add(
                        file,
                        index + 1,
                        format!("It cites {cited}, which does not exist in the pack."),
                    );
                }
            }
            for found in matches(&link, line)? {
                let parent = Path::new(file).parent().unwrap_or(Path::new(""));
                let abs = normalize(&root.join(parent).join(&found[1]));
                if abs.starts_with(&root) && abs != root && !abs.exists() {
                    out.add(
                        file,
                        index + 1,
                        format!("It links {}, which does not exist in the pack.", found[1]),
                    );
                }
            }
        }
    }

    match &context {
        None => out.add(
            &context_file.to_string_lossy(),
            1,
            "The glossary was not found, so its Avoid terms were not checked.".into(),
        ),
        Some(context) => {
            for term in avoid_terms(context)? {
                let words = escape(&term);
                let pattern = format!(
                    r"(?i)(?<![A-Za-z0-9_-]){}(?![A-Za-z0-9_-])",
                    whitespace_runs(&words)
                );
                let re = regex(&pattern)?;
                for file in &files {
                    for (index, line) in text[file].split('\n').enumerate() {
                        if is_match(&re, line)? {
                            out.add(
                                file,
                                index + 1,
                                format!(
                                    "It uses \"{term}\", which {} lists under Avoid.",
                                    context_file.display()
                                ),
                            );
                        }
                    }
                }
            }
        }
    }

    let names = STACK_TERMS
        .iter()
        .map(|t| escape(t))
        .collect::<Vec<_>>()
        .join("|");
    let stack = regex(&format!(r"(?<![A-Za-z0-9_.])({names})(?![A-Za-z0-9_])"))?;
    for file in files.iter().filter(|f| !f.starts_with("stacks/")) {
        for (index, line) in text[file].split('\n').enumerate() {
            for found in matches(&stack, line)? {
                out.add(
                    file,
                    index + 1,
                    format!(
                        "It names {}; stack names belong under stacks/, not in the core pack.",
                        found[1]
                    ),
                );
            }
        }
    }

    Ok(out
        .0
        .into_iter()
        .map(|(file, line, msg)| Finding {
            file: if text.contains_key(&file) {
                pack_dir.join(&file)
            } else {
                PathBuf::from(file)
            },
            line,
            msg,
        })
        .collect())
}

fn whitespace_runs(escaped: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for c in escaped.chars() {
        if c.is_whitespace() {
            if !in_space {
                out.push_str(r"\s+");
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// One `file:line: sentence` per finding.
#[must_use]
pub fn format_findings(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|f| format!("{}:{}: {}", f.file.display(), f.line, f.msg))
        .collect::<Vec<_>>()
        .join("\n")
}
