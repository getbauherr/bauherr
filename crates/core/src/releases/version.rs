//! The version a release proposes and which versions an owner may choose.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bump {
    Major,
    Minor,
    Patch,
}

/// What a merged ticket says about the version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeFacts {
    pub bug: bool,
    pub tags: Vec<String>,
    pub breaking: bool,
}

struct Parts<'a> {
    prefix: &'a str,
    numbers: [u64; 3],
    pre: bool,
}

fn name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.' || b == b'-'
}

/// `v?X.Y.Z(-pre)?(+build)?`, as the readiness rules read a version.
fn parts_of(name: &str) -> Option<Parts<'_>> {
    let (prefix, rest) = name
        .strip_prefix('v')
        .map_or(("", name), |rest| ("v", rest));
    let (rest, build) = rest
        .split_once('+')
        .map_or((rest, None), |(rest, build)| (rest, Some(build)));
    if build.is_some_and(|build| build.is_empty() || !build.bytes().all(name_char)) {
        return None;
    }
    let (core, pre) = rest
        .split_once('-')
        .map_or((rest, None), |(core, pre)| (core, Some(pre)));
    if pre.is_some_and(|pre| pre.is_empty() || !pre.bytes().all(name_char)) {
        return None;
    }
    let mut parts = core.split('.');
    let mut numbers = [0; 3];
    for slot in &mut numbers {
        let digits = parts.next()?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = digits.parse().unwrap_or(u64::MAX);
    }
    parts.next().is_none().then_some(Parts {
        prefix,
        numbers,
        pre: pre.is_some(),
    })
}

/// Whether the name is a version such as `v1.2.3` or `1.2.3-rc.1`.
pub fn is_version(name: &str) -> bool {
    parts_of(name).is_some()
}

/// Whether the name is a version without a pre-release part.
pub fn is_release(name: &str) -> bool {
    parts_of(name).is_some_and(|parts| !parts.pre)
}

fn text(prefix: &str, numbers: [u64; 3]) -> String {
    format!("{prefix}{}.{}.{}", numbers[0], numbers[1], numbers[2])
}

fn key(name: &str) -> &str {
    name.strip_prefix('v').unwrap_or(name)
}

/// Major for a breaking change, minor for a visible feature, else patch.
pub fn bump_of(tickets: &[ChangeFacts]) -> Bump {
    if tickets.iter().any(|ticket| ticket.breaking) {
        Bump::Major
    } else if tickets
        .iter()
        .any(|ticket| !ticket.bug && ticket.tags.iter().any(|tag| tag == "visible"))
    {
        Bump::Minor
    } else {
        Bump::Patch
    }
}

fn raised(numbers: [u64; 3], bump: Bump) -> [u64; 3] {
    let [major, minor, patch] = numbers;
    match bump {
        Bump::Major if major > 0 => [major + 1, 0, 0],
        Bump::Patch => [major, minor, patch + 1],
        _ => [major, minor + 1, 0],
    }
}

/// The next version above the highest release of `existing` (the first of equals keeps its prefix),
/// skipping every version in `existing` or `used`; `None` without a release to start from.
pub fn next_version(existing: &[String], bump: Bump, used: &[String]) -> Option<String> {
    let mut releases: Vec<Parts<'_>> = existing
        .iter()
        .filter_map(|name| parts_of(name))
        .filter(|parts| !parts.pre)
        .collect();
    releases.sort_by_key(|parts| std::cmp::Reverse(parts.numbers));
    let last = releases.first()?;
    let taken: Vec<&str> = existing
        .iter()
        .chain(used)
        .filter(|name| is_version(name))
        .map(|name| key(name))
        .collect();
    let mut numbers = raised(last.numbers, bump);
    while taken
        .iter()
        .any(|name| *name == key(&text(last.prefix, numbers)))
    {
        numbers[2] += 1;
    }
    Some(text(last.prefix, numbers))
}

/// Whether the owner may choose this version: a version without pre-release part, not yet taken.
pub fn valid_version(name: &str, existing: &[String]) -> bool {
    is_version(name) && !name.contains('-') && !existing.iter().any(|tag| key(tag) == key(name))
}
