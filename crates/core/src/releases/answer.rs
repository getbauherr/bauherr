//! Reading the model's answer: cut to the limits, with the plain notes as fallback.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::areas::Area;
use super::notes::{
    Candidate, Classified, Kind, MAX_SENTENCE_WORDS, NewId, NoteItem, TITLE_MAX_WORDS,
    TITLE_MIN_WORDS, item, limits, plain_item, plain_notes, title_of,
};
use super::text::{sentence, title, words};
use crate::limits::{is_js_space, js_trim};

fn parse_answer(raw: &str) -> Option<Vec<Value>> {
    let mut body = js_trim(raw);
    if let Some(rest) = body.strip_prefix("```") {
        body = rest
            .strip_prefix("json")
            .unwrap_or(rest)
            .trim_start_matches(is_js_space);
    }
    if let Some(rest) = body.strip_suffix("```") {
        body = rest.trim_end_matches(is_js_space);
    }
    match serde_json::from_str::<Value>(body).ok()? {
        Value::Object(mut fields) => match fields.remove("items")? {
            Value::Array(items) => Some(items),
            _ => None,
        },
        _ => None,
    }
}

struct Entry {
    area: Option<String>,
    title: Option<String>,
    text: String,
    tickets: Vec<i64>,
}

fn javascript_number(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let trimmed = js_trim(text);
            let radix_digits = |prefixes: [&str; 2], radix: u32| {
                prefixes
                    .iter()
                    .find_map(|prefix| trimmed.strip_prefix(prefix))
                    .filter(|digits| !digits.is_empty())
                    .and_then(|digits| u64::from_str_radix(digits, radix).ok())
            };
            if trimmed.is_empty() {
                0.0
            } else if let Some(n) = radix_digits(["0x", "0X"], 16)
                .or_else(|| radix_digits(["0o", "0O"], 8))
                .or_else(|| radix_digits(["0b", "0B"], 2))
            {
                #[allow(clippy::cast_precision_loss)]
                {
                    n as f64
                }
            } else {
                trimmed.parse::<f64>().ok().filter(|n| n.is_finite())?
            }
        }
        Value::Bool(flag) => f64::from(u8::from(*flag)),
        Value::Null => 0.0,
        Value::Array(items) => match items.as_slice() {
            [] => 0.0,
            [Value::Bool(_)] => return None,
            [one] => javascript_number(one)?,
            _ => return None,
        },
        Value::Object(_) => return None,
    };
    Some(number)
}

/// `z.coerce.number()`: `None` when the value is no number, `Some(None)` for one that is no whole
/// number and so matches no ticket.
#[allow(clippy::option_option)]
fn coerced(value: &Value) -> Option<Option<i64>> {
    let number = javascript_number(value)?;
    #[allow(clippy::cast_possible_truncation)]
    Some((number.fract() == 0.0 && number.abs() < 9e15).then_some(number as i64))
}

fn entry_of(value: &Value) -> Option<Entry> {
    let fields = value.as_object()?;
    if !matches!(fields.get("kind")?.as_str()?, "new" | "fixed") {
        return None;
    }
    let area = match fields.get("area") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    let heading = match fields.get("title") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    let tickets = fields
        .get("tickets")?
        .as_array()?
        .iter()
        .map(coerced)
        .collect::<Option<Vec<_>>>()?;
    Some(Entry {
        area,
        title: heading,
        text: fields.get("text")?.as_str()?.to_owned(),
        tickets: tickets.into_iter().flatten().collect(),
    })
}

struct Pool<'a> {
    owner: HashMap<i64, &'a Candidate>,
    used: HashSet<i64>,
    cut: Vec<i64>,
}

impl Pool<'_> {
    fn kind_of(&self, number: i64) -> Kind {
        if self.owner.get(&number).is_some_and(|entry| entry.facts.bug) {
            Kind::Fixed
        } else {
            Kind::New
        }
    }
}

fn heading_of(heading: Option<&str>, first: &Candidate) -> String {
    let short = title(heading.unwrap_or(""), TITLE_MAX_WORDS);
    if words(&short).len() >= TITLE_MIN_WORDS {
        short
    } else {
        title_of(first)
    }
}

fn from_entry(value: &Value, pool: &mut Pool<'_>, new_id: NewId<'_>) -> Option<NoteItem> {
    let entry = entry_of(value)?;
    let mut known: Vec<i64> = Vec::new();
    for number in &entry.tickets {
        if !known.contains(number) && pool.owner.contains_key(number) && !pool.used.contains(number)
        {
            known.push(*number);
        }
    }
    let kind = known
        .first()
        .map_or(Kind::New, |first| pool.kind_of(*first));
    let (mine, other): (Vec<i64>, Vec<i64>) = known
        .iter()
        .partition(|number| pool.kind_of(**number) == kind);
    pool.cut.extend(other);
    let first = known
        .first()
        .and_then(|number| pool.owner.get(number))
        .copied()?;
    let body = sentence(&entry.text, MAX_SENTENCE_WORDS);
    if body.is_empty() {
        return None;
    }
    let covered: Vec<i64> = if kind == Kind::New {
        let mut seen = HashSet::new();
        mine.iter()
            .flat_map(|number| {
                std::iter::once(*number).chain(pool.owner[number].follow_ups.iter().copied())
            })
            .filter(|number| seen.insert(*number))
            .collect()
    } else {
        mine
    };
    pool.used.extend(&covered);
    let area = entry
        .area
        .as_deref()
        .and_then(Area::from_name)
        .unwrap_or(first.area);
    let heading = (kind == Kind::New).then(|| heading_of(entry.title.as_deref(), first));
    Some(item(kind, area, heading, body, covered, new_id))
}

/// The model's answer cut to the limits; `None` when it is unusable or leaves nothing of a
/// non-empty list. The section follows the ticket type, not the answer.
pub fn limit_notes(raw: &str, classified: &Classified, new_id: NewId<'_>) -> Option<Vec<NoteItem>> {
    let answer = parse_answer(raw)?;
    let mut pool = Pool {
        owner: classified
            .listed
            .iter()
            .flat_map(|entry| {
                std::iter::once(entry.facts.number)
                    .chain(entry.follow_ups.iter().copied())
                    .map(move |number| (number, entry))
            })
            .collect(),
        used: HashSet::new(),
        cut: Vec::new(),
    };
    let mut items: Vec<NoteItem> = answer
        .iter()
        .filter_map(|entry| from_entry(entry, &mut pool, new_id))
        .collect();
    for number in pool.cut.clone() {
        if let Some(entry) = pool
            .owner
            .get(&number)
            .filter(|_| !pool.used.contains(&number))
        {
            items.push(plain_item(entry, new_id));
        }
    }
    let limited = limits(items);
    (!limited.is_empty() || classified.listed.is_empty()).then_some(limited)
}

/// The notes of a release. `answer` is the model's text, `None` when the model failed; the model
/// is not asked at all when nothing is listed.
pub fn notes_from(
    classified: &Classified,
    answer: Option<&str>,
    new_id: NewId<'_>,
) -> Vec<NoteItem> {
    if classified.listed.is_empty() {
        return Vec::new();
    }
    answer
        .and_then(|raw| limit_notes(raw, classified, new_id))
        .unwrap_or_else(|| plain_notes(classified, new_id))
}
