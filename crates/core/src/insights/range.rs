//! Ranges of time, half open `[from, to)`, and the order of version tags.

use std::cmp::Ordering;

use chrono::{DateTime, Duration, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

/// How a range is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RangeInput {
    Dates {
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    },
    Since(DateTime<Utc>),
    Tag(String),
    LastRelease,
}

/// The tag a range starts at and the date of its release, `None` when the forge knows none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagDate {
    pub tag: String,
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RangeError {
    #[error("not a version tag: {0}")]
    NotAVersion(String),
    #[error("no version tag found")]
    NoTag,
    #[error("no release date for tag {0}")]
    NoDate(String),
    #[error("a range must start before it ends")]
    Backwards,
}

struct Version<'a> {
    numbers: [u64; 3],
    pre: Option<&'a str>,
}

fn number(digits: &str) -> u64 {
    digits.parse().unwrap_or(u64::MAX)
}

/// `v?MAJOR.MINOR.PATCH(-pre)?`, without build metadata.
fn version_of(name: &str) -> Option<Version<'_>> {
    let rest = name.strip_prefix('v').unwrap_or(name);
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    if pre.is_some_and(|pre| {
        pre.is_empty()
            || !pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    }) {
        return None;
    }
    let mut parts = core.split('.');
    let mut numbers = [0; 3];
    for slot in &mut numbers {
        let digits = parts.next()?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = number(digits);
    }
    parts.next().is_none().then_some(Version { numbers, pre })
}

fn identifier_order(a: &str, b: &str) -> Ordering {
    let numeric = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if numeric(a) && numeric(b) {
        return number(a).cmp(&number(b));
    }
    a.encode_utf16().cmp(b.encode_utf16())
}

fn pre_order(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let (left, right): (Vec<_>, Vec<_>) = (a.split('.').collect(), b.split('.').collect());
            left.iter()
                .zip(&right)
                .map(|(l, r)| identifier_order(l, r))
                .find(|order| order.is_ne())
                .unwrap_or_else(|| left.len().cmp(&right.len()))
        }
    }
}

/// Semantic-version order of two tags; a release is above its pre-releases.
pub fn compare_versions(a: &str, b: &str) -> Result<Ordering, RangeError> {
    let (Some(left), Some(right)) = (version_of(a), version_of(b)) else {
        let bad = if version_of(a).is_some() { b } else { a };
        return Err(RangeError::NotAVersion(bad.to_owned()));
    };
    Ok(left
        .numbers
        .cmp(&right.numbers)
        .then_with(|| pre_order(left.pre, right.pre)))
}

/// The highest version among the tags, the first of equals; other tags are skipped.
pub fn highest_version_tag(tags: &[String]) -> Option<&String> {
    let mut versions = tags.iter().filter(|tag| version_of(tag).is_some());
    let first = versions.next()?;
    Some(versions.fold(first, |best, tag| {
        if compare_versions(tag, best) == Ok(Ordering::Greater) {
            tag
        } else {
            best
        }
    }))
}

/// The range of the same length directly before.
pub fn previous_range(range: Range) -> Range {
    let length: Duration = range.to - range.from;
    Range {
        from: range.from - length,
        to: range.from,
    }
}

impl RangeInput {
    /// The tag whose release date the range needs; `tags` is read only for `LastRelease`.
    pub fn tag(&self, tags: &[String]) -> Result<Option<String>, RangeError> {
        match self {
            Self::Dates { .. } | Self::Since(_) => Ok(None),
            Self::Tag(tag) => Ok(Some(tag.clone())),
            Self::LastRelease => highest_version_tag(tags)
                .cloned()
                .map(Some)
                .ok_or(RangeError::NoTag),
        }
    }
}

fn checked(range: Range) -> Result<Range, RangeError> {
    if range.from < range.to {
        Ok(range)
    } else {
        Err(RangeError::Backwards)
    }
}

/// The range asked for. `tagged` is the date of `input.tag(..)` when that is a tag.
pub fn resolve_range(
    input: &RangeInput,
    now: DateTime<Utc>,
    tagged: Option<&TagDate>,
) -> Result<Range, RangeError> {
    match (input, tagged) {
        (RangeInput::Dates { from, to }, _) => checked(Range {
            from: *from,
            to: *to,
        }),
        (RangeInput::Since(from), _) => checked(Range {
            from: *from,
            to: now,
        }),
        (_, Some(TagDate { tag, created_at })) => {
            let from = created_at.ok_or_else(|| RangeError::NoDate(tag.clone()))?;
            checked(Range { from, to: now })
        }
        (_, None) => Err(RangeError::NoTag),
    }
}
