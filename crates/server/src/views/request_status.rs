//! How a request reads in the portal: a status word with its tone and mark, and the rows a viewer sees.

use bauherr_core::events::Closed;
use bauherr_core::lifecycle::Role;
use bauherr_core::views::stages::Ended;
use bauherr_core::views::status::{StatusInput, TicketStatus, status_of};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::rows::{TicketRow, TicketRowView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum RequestBucket {
    Open,
    Live,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub enum RequestMark {
    #[serde(rename = "!")]
    Attention,
    #[serde(rename = "·")]
    Dot,
    #[serde(rename = "◐")]
    Working,
    #[serde(rename = "✓")]
    Done,
    #[serde(rename = "×")]
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum RequestTone {
    Neutral,
    Accent,
    Ok,
    Warn,
}

/// What the portal shows for a filter: a bucket, or the requests of the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum RequestFilter {
    Open,
    Live,
    Closed,
    Mine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RequestStatus {
    pub word: String,
    pub tone: RequestTone,
    pub mark: RequestMark,
    pub bucket: RequestBucket,
}

/// A request row with its status and whether the viewer sent it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestListRow {
    pub row: TicketRowView,
    pub status: RequestStatus,
    pub mine: bool,
}

/// Who is looking: the forge logins of the account (lower case) and the requests it sent in the portal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Viewer {
    pub forge_logins: Vec<String>,
    pub sent_record_ids: Vec<i64>,
}

/// The lower-cased, trimmed, non-empty entries of a comma separated list of forge logins.
pub fn logins_of(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|login| login.trim().to_lowercase())
        .filter(|login| !login.is_empty())
        .collect()
}

fn open(word: &str, tone: RequestTone, mark: RequestMark) -> RequestStatus {
    RequestStatus {
        word: word.to_owned(),
        tone,
        mark,
        bucket: RequestBucket::Open,
    }
}

fn close_reason(closed_as: Closed) -> &'static str {
    match closed_as {
        Closed::NotABug => "not a bug",
        Closed::Duplicate => "duplicate",
        Closed::NotPlanned => "not planned",
        Closed::Discarded => "discarded",
        Closed::ClosedOnForge => "closed in the issue tracker",
        Closed::Archived => "archived",
        Closed::Answered => "answered",
    }
}

fn open_status(row: &TicketRow, mine: bool) -> RequestStatus {
    let status = status_of(&StatusInput {
        stage: row.stage,
        waiting_on: row.waiting_on,
        card: row.card.as_ref().map(|stored| &stored.shown),
        parked: row.parked.as_deref(),
        has_run: row.run.is_some(),
        reviewer: row
            .run
            .as_ref()
            .is_some_and(|run| run.role == Role::Reviewer),
        claimed: row.run.as_ref().is_some_and(|run| run.leased_by.is_some()),
        no_session: false,
        question_drafted: row.question_drafted,
        ended: row.ended,
    });
    let received = || open("Received", RequestTone::Neutral, RequestMark::Dot);
    match status {
        TicketStatus::Queued if row.stage == bauherr_core::events::Stage::Intake => received(),
        TicketStatus::ReporterAsked => open(
            if mine {
                "Waiting for you"
            } else {
                "Waiting for the requester"
            },
            RequestTone::Warn,
            RequestMark::Attention,
        ),
        TicketStatus::BriefNeedsApproval => open(
            "Plan waiting for approval",
            RequestTone::Neutral,
            RequestMark::Dot,
        ),
        TicketStatus::ResultReady => open("Ready to try", RequestTone::Ok, RequestMark::Done),
        TicketStatus::Triaging | TicketStatus::QuestionDrafted => received(),
        _ => open("In progress", RequestTone::Accent, RequestMark::Working),
    }
}

/// The status of a request for the person who asks for it; `mine` says whether they sent it.
pub fn request_status(row: &TicketRow, mine: bool) -> RequestStatus {
    match row.ended {
        Some(Ended::Accepted) => RequestStatus {
            word: "Live".to_owned(),
            tone: RequestTone::Ok,
            mark: RequestMark::Done,
            bucket: RequestBucket::Live,
        },
        Some(Ended::Closed) => RequestStatus {
            word: row.closed_as.map_or_else(
                || "Closed".to_owned(),
                |closed_as| format!("Closed: {}", close_reason(closed_as)),
            ),
            tone: RequestTone::Neutral,
            mark: RequestMark::Closed,
            bucket: RequestBucket::Closed,
        },
        None => open_status(row, mine),
    }
}

/// The rows with their status, newest change first.
pub fn list_requests(rows: &[TicketRow], viewer: &Viewer) -> Vec<RequestListRow> {
    let mut list: Vec<(&TicketRow, RequestListRow)> = rows
        .iter()
        .map(|row| {
            let mine = viewer.forge_logins.contains(&row.reporter.to_lowercase())
                || viewer.sent_record_ids.contains(&row.record_id);
            let entry = RequestListRow {
                row: TicketRowView::from(row),
                status: request_status(row, mine),
                mine,
            };
            (row, entry)
        })
        .collect();
    list.sort_by_key(|entry| std::cmp::Reverse(entry.0.changed_at));
    list.into_iter().map(|(_, entry)| entry).collect()
}
