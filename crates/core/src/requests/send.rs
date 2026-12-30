use super::RequestError;
use super::draft::{DraftData, DraftFile, DraftState};
use super::fields::{fields, readiness, type_word};
use crate::events::CommentRole;
use crate::limits::{js_trim, utf16_prefix};
use crate::record::schema::{RecordSource, RecordType, SourceForge};
use crate::text::markdown::{inert, inert_block};

/// The reference the forge dedupes the issue of a request by.
pub fn reference_of(conversation_id: i64) -> String {
    format!("bauherr-request-{conversation_id}")
}

/// The words the issue uses for who asked.
pub const fn author_words(role: CommentRole) -> &'static str {
    match role {
        CommentRole::ProductOwner => "a product owner",
        CommentRole::Bauherr => "the Bauherr",
    }
}

/// The title of the issue: the draft title, else the first filled field, at most 120 characters; fields in the order
/// the database stores them (shorter keys first).
pub fn title_of(data: &DraftData) -> String {
    let mut entries: Vec<(&String, &String)> = data.fields.iter().collect();
    entries.sort_by_key(|(key, _)| (key.len(), key.as_str()));
    let first = entries
        .into_iter()
        .map(|(_, value)| value.as_str())
        .find(|value| !js_trim(value).is_empty())
        .unwrap_or("New request");
    let title = if data.title.is_empty() {
        first
    } else {
        &data.title
    };
    utf16_prefix(&inert(title), 120).to_owned()
}

/// The body of the issue; `link` is the signed public address of a file.
pub fn body_of(
    data: &DraftData,
    files: &[DraftFile],
    role: CommentRole,
    link: impl Fn(&DraftFile) -> String,
) -> Result<String, RequestError> {
    let kind = data
        .kind
        .ok_or_else(|| RequestError::Invalid("The request has no type yet.".to_owned()))?;
    let summary = match inert_block(&data.summary) {
        empty if empty.is_empty() => inert_block(&title_of(data)),
        text => text,
    };
    let mut parts = vec![
        format!("Type: {}", type_word(kind)),
        format!("Requested by {} in Bauherr.", author_words(role)),
        format!("## Summary\n\n{summary}"),
    ];
    for field in fields(kind) {
        let value = data
            .fields
            .get(field.key)
            .map_or("", |value| js_trim(value));
        if !value.is_empty() {
            parts.push(format!("## {}\n\n{}", field.label, inert_block(value)));
        }
    }
    if !files.is_empty() {
        let attached: Vec<String> = files
            .iter()
            .map(|file| {
                let link = format!("[{}]({})", inert_block(&file.name), link(file));
                let image = if file.content_type.starts_with("image/") {
                    "!"
                } else {
                    ""
                };
                format!("- {image}{link}")
            })
            .collect();
        parts.push(format!("## Files\n\n{}", attached.join("\n")));
    }
    Ok(parts.join("\n\n"))
}

/// The type of a draft that may be sent: open, typed, not a question, every field filled.
pub fn sendable_type(state: DraftState, data: &DraftData) -> Result<RecordType, RequestError> {
    let invalid = |text: String| RequestError::Invalid(text);
    let Some(kind) = data.kind.filter(|_| state == DraftState::Open) else {
        return Err(invalid("This request cannot be sent.".to_owned()));
    };
    if kind == RecordType::Question {
        return Err(invalid(
            "A question is answered here: close it, or turn it into a bug or a change first."
                .to_owned(),
        ));
    }
    let ready = readiness(kind, &data.fields);
    if !ready.complete {
        let labels: Vec<&str> = ready.missing.iter().map(|field| field.label).collect();
        return Err(invalid(format!("Still missing: {}.", labels.join(", "))));
    }
    Ok(kind)
}

/// The source of the Ticket a sent request becomes.
pub fn request_source(
    forge: SourceForge,
    repo: &str,
    number: i64,
    reporter: &str,
    role: CommentRole,
) -> RecordSource {
    RecordSource {
        forge,
        repo: repo.to_owned(),
        number,
        reporter: reporter.to_owned(),
        reporter_role: Some(role),
        external: role == CommentRole::ProductOwner,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    }
}

/// A draft that is not open takes no more changes.
pub fn ensure_open(state: DraftState) -> Result<(), RequestError> {
    if state == DraftState::Open {
        Ok(())
    } else {
        Err(RequestError::Invalid(
            "This request is already finished.".to_owned(),
        ))
    }
}

/// The comment that joins an open request.
pub fn join_comment(role: CommentRole, data: &DraftData) -> String {
    let who = match role {
        CommentRole::ProductOwner => "Another product owner",
        CommentRole::Bauherr => "The Bauherr",
    };
    let said = if data.title.is_empty() {
        &data.summary
    } else {
        &data.title
    };
    format!("{who} has the same request: {}", inert_block(said))
}

/// The draft after the owner picked the type: confirmed, no answer and no questions pending.
pub fn choose_type(data: &DraftData, kind: RecordType) -> DraftData {
    DraftData {
        kind: Some(kind),
        type_confirmed: true,
        answer: None,
        questions: Vec::new(),
        ..data.clone()
    }
}
