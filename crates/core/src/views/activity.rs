//! The Activity of a ticket: every event as a sentence and a Timeline mark, owner comments folded in.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::decisions::OWN_ANSWER;
use crate::events::{Actor, AppEvent, EventType, Stage};
use crate::limits::{utf16_len, utf16_prefix};

use super::iso::iso;
use super::labels::label_of;
use super::timeline::{TimelineKind, TimelineTone, timeline_of};

/// An event as the log stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedEvent {
    pub id: i64,
    pub event: AppEvent,
    pub actor: Actor,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EventView {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: EventType,
    pub actor: Actor,
    pub at: String,
    pub label: String,
    #[serde(rename = "kind")]
    pub mark_kind: TimelineKind,
    pub tone: TimelineTone,
    pub state: Option<String>,
    pub enters: Option<Stage>,
}

const ANSWER_MARK: &str = "\nAnswer: ";
const QUESTION_MARK: &str = "Question: ";

fn with_comment(previous: &AppEvent, label: &str, note: &str) -> String {
    let mut comment = note;
    if let AppEvent::QuestionAnswered { option } = previous
        && note.starts_with(QUESTION_MARK)
        && let Some(at) = note.find(ANSWER_MARK)
    {
        let answer = &note[at + ANSWER_MARK.len()..];
        if option == OWN_ANSWER {
            return format!("The owner answered in their own words: {answer}");
        }
        let skipped = utf16_prefix(answer, utf16_len(option) + 1).len();
        comment = &answer[skipped..];
    }
    if comment.is_empty() {
        label.to_owned()
    } else {
        format!("{label}. Comment: {comment}")
    }
}

fn approved_after(approved: bool, event: &AppEvent) -> bool {
    match event {
        AppEvent::BriefApproved { .. } => true,
        AppEvent::BriefSubmitted { .. } | AppEvent::BriefChangesRequested { .. } => false,
        _ => approved,
    }
}

/// The views of a ticket's events in log order; an owner note after an event joins that event's sentence.
pub fn activity_of(events: &[LoggedEvent]) -> Vec<EventView> {
    let mut views: Vec<EventView> = Vec::new();
    let mut previous: Option<&AppEvent> = None;
    let mut approved = false;
    for logged in events {
        let event = &logged.event;
        if let (AppEvent::OwnerNote { note }, Some(before), Some(last)) =
            (event, previous, views.last_mut())
        {
            last.label = with_comment(before, &last.label, note);
            continue;
        }
        let label = match event {
            AppEvent::BriefChangesRequested { note } if approved => {
                format!("Sent back to Brief: {note}")
            }
            _ => label_of(event),
        };
        let timeline = timeline_of(event);
        views.push(EventView {
            id: logged.id,
            kind: event.kind(),
            actor: logged.actor,
            at: iso(&logged.created_at),
            label,
            mark_kind: timeline.mark.kind,
            tone: timeline.mark.tone,
            state: timeline.mark.state.map(str::to_owned),
            enters: timeline.enters,
        });
        previous = Some(event);
        approved = approved_after(approved, event);
    }
    views
}
