//! Strict reading of stored and submitted JSON: the same rules, issue order and sentences as the
//! zod schemas the data was written with.
//!
//! A reading function answers `None` when the value is of the wrong kind; an optional or nullable
//! value that is absent reads as `Some(None)`.

#![allow(clippy::option_option)]

use serde_json::{Map, Value};

use super::{js_trim, text_len};

pub type Fields = Map<String, Value>;

const MAX_SAFE: f64 = 9_007_199_254_740_991.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub path: Vec<String>,
    pub message: String,
}

impl Issue {
    pub fn path_text(&self) -> String {
        self.path.join(".")
    }
}

/// How far an issue stops the checks around it: `Soft` skips refinements, `Hard` also length checks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    No,
    Soft,
    Hard,
}

#[derive(Clone, Copy, Default)]
pub struct Text {
    pub trim: bool,
    pub min: usize,
    pub max: Option<usize>,
}

impl Text {
    pub const ANY: Self = Self {
        trim: false,
        min: 0,
        max: None,
    };
    pub const FILLED: Self = Self {
        trim: false,
        min: 1,
        max: None,
    };
    pub const ID: Self = Self {
        trim: true,
        min: 1,
        max: None,
    };

    #[must_use]
    pub const fn max(self, max: usize) -> Self {
        Self {
            max: Some(max),
            ..self
        }
    }
}

#[derive(Clone, Copy)]
pub enum Bound {
    Above(i64),
    Min(i64),
    Max(i64),
}

#[derive(Default)]
pub struct Reader {
    path: Vec<String>,
    issues: Vec<(Issue, Stop)>,
}

fn kind_of(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn within(prefix: &str) -> Self {
        Self {
            path: vec![prefix.to_owned()],
            issues: Vec::new(),
        }
    }

    fn push(&mut self, message: String, stop: Stop) {
        self.issues.push((
            Issue {
                path: self.path.clone(),
                message,
            },
            stop,
        ));
    }

    /// An issue of a rule across fields; it stops nothing else.
    pub fn issue(&mut self, message: impl Into<String>) {
        self.push(message.into(), Stop::No);
    }

    pub fn issue_at(&mut self, path: &[&str], message: impl Into<String>) {
        let depth = self.path.len();
        self.path.extend(path.iter().map(|part| (*part).to_owned()));
        self.issue(message);
        self.path.truncate(depth);
    }

    pub fn mark(&self) -> usize {
        self.issues.len()
    }

    /// Whether the values read since `mark` are of the right kind, so rules across fields may run.
    pub fn sound_since(&self, mark: usize) -> bool {
        self.issues[mark..]
            .iter()
            .all(|(_, stop)| *stop == Stop::No)
    }

    pub fn at<T>(&mut self, key: &str, read: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(key.to_owned());
        let value = read(self);
        self.path.pop();
        value
    }

    pub fn field<T>(
        &mut self,
        fields: &Fields,
        key: &str,
        read: impl FnOnce(&mut Self, Option<&Value>) -> Option<T>,
    ) -> Option<T> {
        self.at(key, |reader| read(reader, fields.get(key)))
    }

    pub fn finish<T>(self, value: Option<T>) -> Result<T, Vec<Issue>> {
        match value {
            Some(value) if self.issues.is_empty() => Ok(value),
            _ => Err(self.issues.into_iter().map(|(issue, _)| issue).collect()),
        }
    }

    /// A value that is not the one thing allowed here.
    pub fn expected(&mut self, what: &str) {
        self.push(format!("Invalid input: expected {what}"), Stop::Soft);
    }

    fn wrong_kind(&mut self, expected: &str, value: Option<&Value>) {
        self.push(
            format!(
                "Invalid input: expected {expected}, received {}",
                kind_of(value)
            ),
            Stop::Soft,
        );
    }

    fn length(&mut self, value: Option<&Value>, min: usize, max: Option<usize>) {
        let (noun, unit, len) = match value {
            Some(Value::String(text)) => ("string", "characters", text_len(text)),
            Some(Value::Array(items)) => ("array", "items", items.len()),
            _ => return,
        };
        self.length_of(noun, unit, len, min, max);
    }

    fn length_of(&mut self, noun: &str, unit: &str, len: usize, min: usize, max: Option<usize>) {
        if len < min {
            self.push(
                format!("Too small: expected {noun} to have >={min} {unit}"),
                Stop::No,
            );
        }
        if let Some(max) = max.filter(|max| len > *max) {
            self.push(
                format!("Too big: expected {noun} to have <={max} {unit}"),
                Stop::No,
            );
        }
    }

    pub fn text(&mut self, value: Option<&Value>, rule: Text) -> Option<String> {
        let Some(Value::String(raw)) = value else {
            self.wrong_kind("string", value);
            self.length(value, rule.min, rule.max);
            return None;
        };
        let text = if rule.trim { js_trim(raw) } else { raw };
        self.length_of("string", "characters", text_len(text), rule.min, rule.max);
        Some(text.to_owned())
    }

    /// A text that must also match a pattern; `shown` is the pattern or the whole sentence.
    pub fn matching(
        &mut self,
        value: Option<&Value>,
        rule: Text,
        matches: fn(&str) -> bool,
        shown: &str,
    ) -> Option<String> {
        let text = self.text(value, rule)?;
        if !matches(&text) {
            let message = if shown.starts_with('/') {
                format!("Invalid string: must match pattern {shown}")
            } else {
                shown.to_owned()
            };
            self.push(message, Stop::No);
        }
        Some(text)
    }

    pub fn instant(&mut self, value: Option<&Value>) -> Option<String> {
        self.matching(value, Text::ANY, is_iso_instant, "Invalid ISO datetime")
    }

    pub fn boolean(&mut self, value: Option<&Value>) -> Option<bool> {
        if let Some(Value::Bool(flag)) = value {
            return Some(*flag);
        }
        self.wrong_kind("boolean", value);
        None
    }

    pub fn number(&mut self, value: Option<&Value>, bounds: &[Bound]) -> Option<f64> {
        let Some(number) = value.and_then(Value::as_f64) else {
            self.wrong_kind("number", value);
            return None;
        };
        self.bounds(number, bounds);
        Some(number)
    }

    pub fn int(&mut self, value: Option<&Value>, bounds: &[Bound]) -> Option<i64> {
        let Some(number) = value.and_then(Value::as_f64) else {
            self.wrong_kind("number", value);
            return None;
        };
        if number.fract() != 0.0 {
            self.push(
                "Invalid input: expected int, received number".to_owned(),
                Stop::Hard,
            );
            return None;
        }
        if number > MAX_SAFE {
            self.push(
                "Too big: expected int to be <=9007199254740991".to_owned(),
                Stop::No,
            );
        }
        if number < -MAX_SAFE {
            self.push(
                "Too small: expected int to be >=-9007199254740991".to_owned(),
                Stop::No,
            );
        }
        self.bounds(number, bounds);
        #[allow(clippy::cast_possible_truncation)]
        Some(value.and_then(Value::as_i64).unwrap_or(number as i64))
    }

    fn bounds(&mut self, number: f64, bounds: &[Bound]) {
        #[allow(clippy::cast_precision_loss)]
        for bound in bounds {
            match *bound {
                Bound::Above(limit) if number <= limit as f64 => {
                    self.push(
                        format!("Too small: expected number to be >{limit}"),
                        Stop::No,
                    );
                }
                Bound::Min(limit) if number < limit as f64 => {
                    self.push(
                        format!("Too small: expected number to be >={limit}"),
                        Stop::No,
                    );
                }
                Bound::Max(limit) if number > limit as f64 => {
                    self.push(
                        format!("Too big: expected number to be <={limit}"),
                        Stop::No,
                    );
                }
                _ => {}
            }
        }
    }

    pub fn choice<T: Copy>(&mut self, value: Option<&Value>, options: &[(&str, T)]) -> Option<T> {
        let found = value
            .and_then(Value::as_str)
            .and_then(|word| options.iter().find(|(name, _)| *name == word));
        if let Some((_, option)) = found {
            return Some(*option);
        }
        let names: Vec<String> = options
            .iter()
            .map(|(name, _)| format!("\"{name}\""))
            .collect();
        let message = match names.as_slice() {
            [only] => format!("Invalid input: expected {only}"),
            _ => format!("Invalid option: expected one of {}", names.join("|")),
        };
        self.push(message, Stop::Soft);
        None
    }

    pub fn object<'a>(&mut self, value: Option<&'a Value>) -> Option<&'a Fields> {
        if let Some(Value::Object(fields)) = value {
            return Some(fields);
        }
        self.wrong_kind("object", value);
        None
    }

    /// Names the keys a strict object does not know; call it after the fields were read.
    pub fn strict(&mut self, fields: &Fields, known: &[&str]) {
        let unknown: Vec<String> = fields
            .keys()
            .filter(|key| !known.contains(&key.as_str()))
            .map(|key| format!("\"{key}\""))
            .collect();
        match unknown.len() {
            0 => {}
            1 => self.issue(format!("Unrecognized key: {}", unknown[0])),
            _ => self.issue(format!("Unrecognized keys: {}", unknown.join(", "))),
        }
    }

    pub fn list<T>(
        &mut self,
        value: Option<&Value>,
        min: usize,
        max: Option<usize>,
        mut read: impl FnMut(&mut Self, Option<&Value>) -> Option<T>,
    ) -> Option<Vec<T>> {
        let Some(Value::Array(items)) = value else {
            self.wrong_kind("array", value);
            self.length(value, min, max);
            return None;
        };
        if let Some(max) = max.filter(|max| items.len() > *max) {
            self.push(
                format!("Too big: expected array to have <={max} items"),
                Stop::Hard,
            );
            return None;
        }
        let read: Vec<Option<T>> = items
            .iter()
            .enumerate()
            .map(|(index, item)| self.at(&index.to_string(), |reader| read(reader, Some(item))))
            .collect();
        self.length_of("array", "items", items.len(), min, None);
        read.into_iter().collect()
    }

    pub fn texts(
        &mut self,
        value: Option<&Value>,
        min: usize,
        max: Option<usize>,
        rule: Text,
    ) -> Option<Vec<String>> {
        self.list(value, min, max, |reader, item| reader.text(item, rule))
    }

    pub fn optional<T>(
        &mut self,
        value: Option<&Value>,
        read: impl FnOnce(&mut Self, Option<&Value>) -> Option<T>,
    ) -> Option<Option<T>> {
        match value {
            None => Some(None),
            given => read(self, given).map(Some),
        }
    }

    pub fn nullable<T>(
        &mut self,
        value: Option<&Value>,
        read: impl FnOnce(&mut Self, Option<&Value>) -> Option<T>,
    ) -> Option<Option<T>> {
        match value {
            Some(Value::Null) => Some(None),
            given => read(self, given).map(Some),
        }
    }
}

fn digits(text: &str, count: usize) -> Option<u32> {
    (text.len() == count && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// `YYYY-MM-DDTHH:MM:SS[.fff]Z` with a real calendar date, as `z.iso.datetime()` takes it.
pub fn is_iso_instant(text: &str) -> bool {
    let Some((date, time)) = text.split_once('T') else {
        return false;
    };
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (digits(year, 4), digits(month, 2), digits(day, 2))
    else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if day == 0 || day > days {
        return false;
    }
    let Some(time) = time.strip_suffix('Z') else {
        return false;
    };
    let (clock, fraction) = time
        .split_once('.')
        .map_or((time, None), |(clock, fraction)| (clock, Some(fraction)));
    if fraction.is_some_and(|fraction| {
        fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return false;
    }
    let mut parts = clock.split(':');
    let (Some(hour), Some(minute), Some(second), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    matches!((digits(hour, 2), digits(minute, 2), digits(second, 2)), (Some(h), Some(m), Some(s)) if h < 24 && m < 60 && s < 60)
}

/// Declares a closed set of words as an enum that serializes as the word.
macro_rules! words {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        $vis enum $name {
            $(#[serde(rename = $word)] $variant),+
        }

        impl $name {
            pub const WORDS: &'static [(&'static str, Self)] = &[$(($word, Self::$variant)),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }

            pub fn from_word(word: &str) -> Option<Self> {
                Self::WORDS.iter().find(|(name, _)| *name == word).map(|(_, value)| *value)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use words;

/// Whether `text` is `prefix` followed by a counting number without leading zero, like `c12`.
pub fn is_numbered(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|number| {
        let mut digits = number.bytes();
        matches!(digits.next(), Some(b'1'..=b'9')) && digits.all(|digit| digit.is_ascii_digit())
    })
}
