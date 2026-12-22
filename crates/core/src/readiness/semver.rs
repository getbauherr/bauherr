use std::cmp::Ordering;

const VERSION_INPUTS: [&str; 7] = [
    "version",
    "tag",
    "sha",
    "ref",
    "release_version",
    "version_tag",
    "commit_sha",
];

struct Version<'a> {
    numbers: [&'a str; 3],
    pre: Option<&'a str>,
}

fn is_tag_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == '-'
}

fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

fn parse(name: &str) -> Option<Version<'_>> {
    let rest = name.strip_prefix('v').unwrap_or(name);
    let (major, rest) = digits(rest)?;
    let (minor, rest) = digits(rest.strip_prefix('.')?)?;
    let (patch, rest) = digits(rest.strip_prefix('.')?)?;
    let (pre, rest) = match rest.strip_prefix('-') {
        Some(after) => {
            let end = after.find(|c: char| !is_tag_char(c)).unwrap_or(after.len());
            (end > 0).then(|| (Some(&after[..end]), &after[end..]))?
        }
        None => (None, rest),
    };
    let build_ok = rest.is_empty()
        || rest
            .strip_prefix('+')
            .is_some_and(|build| !build.is_empty() && build.chars().all(is_tag_char));
    build_ok.then_some(Version {
        numbers: [major, minor, patch],
        pre,
    })
}

fn compare_numbers(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// One part of a pre-release in collation order: `-` before `.` before numbers before letters.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Piece<'a> {
    Dash,
    Dot,
    Number(&'a str),
    Letter(char),
    Other(char),
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            let (number, tail) = digits(rest).unwrap_or((rest, ""));
            out.push(Piece::Number(number));
            rest = tail;
            continue;
        }
        out.push(match c {
            '-' => Piece::Dash,
            '.' => Piece::Dot,
            c if c.is_ascii_alphabetic() => Piece::Letter(c.to_ascii_lowercase()),
            c => Piece::Other(c),
        });
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn piece_order(a: &Piece, b: &Piece) -> Ordering {
    match (a, b) {
        (Piece::Number(a), Piece::Number(b)) => compare_numbers(a, b),
        _ => a.cmp(b),
    }
}

/// `localeCompare(b, 'en', { numeric: true })` for the characters a pre-release holds.
fn collate(a: &str, b: &str) -> Ordering {
    let (left, right) = (pieces(a), pieces(b));
    let primary = left
        .iter()
        .zip(&right)
        .map(|(x, y)| piece_order(x, y))
        .find(|order| order.is_gt() || order.is_lt())
        .unwrap_or_else(|| left.len().cmp(&right.len()));
    primary.then_with(|| {
        let lower_first = |x: char, y: char| match (x.is_ascii_uppercase(), y.is_ascii_uppercase())
        {
            (false, true) => Ordering::Less,
            (true, false) => Ordering::Greater,
            _ => Ordering::Equal,
        };
        a.chars()
            .zip(b.chars())
            .filter(|(x, y)| x.is_ascii_alphabetic() && y.is_ascii_alphabetic())
            .map(|(x, y)| lower_first(x, y))
            .find(|order| order.is_gt() || order.is_lt())
            .unwrap_or(Ordering::Equal)
    })
}

fn compare_versions(a: &Version, b: &Version) -> Ordering {
    for at in 0..3 {
        let order = compare_numbers(a.numbers[at], b.numbers[at]);
        if order.is_ne() {
            return order;
        }
    }
    match (a.pre, b.pre) {
        (Some(a), Some(b)) => collate(a, b),
        (a, b) => b.is_some().cmp(&a.is_some()),
    }
}

pub fn is_version(name: &str) -> bool {
    parse(name).is_some()
}

/// The names that are semantic versions, newest first; a pre-release ranks below its final version.
pub fn sort_versions(names: &[String]) -> Vec<String> {
    let mut versions: Vec<(&String, Version)> = names
        .iter()
        .filter_map(|name| parse(name).map(|version| (name, version)))
        .collect();
    versions.sort_by(|a, b| compare_versions(&b.1, &a.1));
    versions.into_iter().map(|(name, _)| name.clone()).collect()
}

pub fn highest_version(names: &[String]) -> Option<String> {
    sort_versions(names).into_iter().next()
}

/// A version without a pre-release part.
pub fn is_release(name: &str) -> bool {
    parse(name).is_some_and(|version| version.pre.is_none())
}

pub fn releases_only(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| is_release(name))
        .cloned()
        .collect()
}

/// The name of the workflow input that takes a version, tag or commit; whole names only.
pub fn version_input_of(inputs: &[String]) -> Option<String> {
    inputs
        .iter()
        .find(|name| VERSION_INPUTS.contains(&name.to_lowercase().as_str()))
        .cloned()
}
