//! The pure side of storing release notes: the facts of a ticket and the owner's edits of an item.

use serde_json::Value;

use super::areas::Area;
use super::notes::{
    Kind, MAX_SENTENCE_WORDS, NewId, NoteItem, TITLE_MAX_WORDS, TITLE_MIN_WORDS, TicketFacts,
};
use super::text::{sentence, title, words};

/// What the owner types for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEdit {
    pub title: String,
    pub text: String,
    pub area: String,
}

struct Cleaned {
    area: Area,
    title: Option<String>,
    text: String,
}

fn clean_edit(kind: Kind, edit: &ItemEdit) -> Cleaned {
    let heading = title(&edit.title, TITLE_MAX_WORDS);
    Cleaned {
        area: Area::from_name(&edit.area).unwrap_or(Area::Factory),
        title: match kind {
            Kind::Fixed => None,
            Kind::New if words(&heading).len() >= TITLE_MIN_WORDS => Some(heading),
            Kind::New => Some(String::new()),
        },
        text: sentence(&edit.text, MAX_SENTENCE_WORDS),
    }
}

/// The items with one item rewritten by the owner; an edit without text, or a new item without
/// a title of two words, changes nothing.
pub fn edit_item(items: &[NoteItem], id: &str, edit: &ItemEdit) -> Vec<NoteItem> {
    items
        .iter()
        .map(|entry| {
            let next = clean_edit(entry.kind, edit);
            let unusable = next.text.is_empty()
                || (entry.kind == Kind::New && next.title.as_deref() == Some(""));
            if entry.id != id || unusable {
                return entry.clone();
            }
            NoteItem {
                area: next.area,
                title: next.title,
                text: next.text,
                edited: true,
                ..entry.clone()
            }
        })
        .collect()
}

/// The items with one the owner added for the tickets of the release.
pub fn add_item(
    items: &[NoteItem],
    kind: Kind,
    edit: &ItemEdit,
    release: &[i64],
    new_id: NewId<'_>,
) -> Vec<NoteItem> {
    let next = clean_edit(kind, edit);
    let mut items = items.to_vec();
    if next.text.is_empty() || (kind == Kind::New && next.title.as_deref() == Some("")) {
        return items;
    }
    items.push(NoteItem {
        id: new_id(),
        kind,
        area: next.area,
        title: next.title,
        text: next.text,
        tickets: release.to_vec(),
        edited: false,
        added: true,
        removed: false,
    });
    items
}

/// The items without an added one the owner removed; a generated one stays, marked removed.
pub fn remove_item(items: &[NoteItem], id: &str) -> Vec<NoteItem> {
    items
        .iter()
        .filter_map(|entry| match (entry.id == id, entry.added) {
            (false, _) => Some(entry.clone()),
            (true, true) => None,
            (true, false) => Some(NoteItem {
                removed: true,
                ..entry.clone()
            }),
        })
        .collect()
}

/// The ticket numbers a text names as `#12`, except one written as `owner/repo#12` or after a
/// name character, and except `own`.
pub fn referenced_in(own: i64, texts: &[&str]) -> Vec<i64> {
    let text = texts.join(" ");
    let bytes = text.as_bytes();
    let mut found: Vec<i64> = Vec::new();
    for (at, byte) in bytes.iter().enumerate() {
        let after_name = at > 0
            && (bytes[at - 1].is_ascii_alphanumeric()
                || matches!(bytes[at - 1], b'_' | b'/' | b'.' | b'-'));
        if *byte != b'#' || after_name {
            continue;
        }
        let digits: String = text[at + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(number) = digits.parse::<i64>()
            && number != own
            && !found.contains(&number)
        {
            found.push(number);
        }
    }
    found
}

struct RecordFacts {
    bug: bool,
    goal: String,
    areas: Vec<String>,
    related: Vec<i64>,
    changes: Vec<String>,
}

fn string_of(fields: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, ()> {
    match fields.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(()),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn record_facts(data: &Value) -> Option<RecordFacts> {
    let fields = data.as_object()?;
    let kind = string_of(fields, "type").ok()?;
    let goal = string_of(fields, "goal").ok()?;
    let areas = match fields.get("risk") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Object(risk)) => risk
            .get("areas")?
            .as_array()?
            .iter()
            .map(|area| area.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    let related = match fields.get("relations") {
        None => Vec::new(),
        Some(Value::Array(relations)) => relations
            .iter()
            .map(|relation| relation.as_object()?.get("ticket")?.as_f64())
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .filter(|number| number.fract() == 0.0 && number.abs() < 9e15)
            .map(|number| number as i64)
            .collect(),
        Some(_) => return None,
    };
    let changes = match fields.get("result") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Object(result)) => {
            let mut visible = Vec::new();
            for change in result.get("changes")?.as_array()? {
                let change = change.as_object()?;
                let (text, tag) = (change.get("text")?.as_str()?, change.get("tag")?.as_str()?);
                if tag == "visible" {
                    visible.push(text.to_owned());
                }
            }
            visible
        }
        Some(_) => return None,
    };
    Some(RecordFacts {
        bug: kind.as_deref() == Some("bug"),
        goal: goal.unwrap_or_default(),
        areas,
        related,
        changes,
    })
}

/// The facts of a merged ticket for the notes. `data` is the record's data, `body` the body of
/// its issue; data that does not read gives no facts.
pub fn ticket_facts(
    number: i64,
    title: &str,
    visible: bool,
    data: Option<&Value>,
    body: Option<&str>,
) -> TicketFacts {
    let record = data.and_then(record_facts).unwrap_or(RecordFacts {
        bug: false,
        goal: String::new(),
        areas: Vec::new(),
        related: Vec::new(),
        changes: Vec::new(),
    });
    let referenced = referenced_in(number, &[title, &record.goal, body.unwrap_or("")]);
    let mut unique: Vec<i64> = Vec::new();
    for named in record.related.into_iter().chain(referenced) {
        if !unique.contains(&named) {
            unique.push(named);
        }
    }
    TicketFacts {
        number,
        title: title.to_owned(),
        visible,
        bug: record.bug,
        goal: record.goal,
        changes: record.changes,
        areas: record.areas,
        names: unique,
    }
}
