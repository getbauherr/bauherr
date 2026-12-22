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

#[cfg(test)]
mod tests {
    use bauherr_core::events::Stage;
    use bauherr_core::lifecycle::CardKind;
    use bauherr_core::state::Card;
    use bauherr_core::views::status::WaitingOn;
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;
    use crate::store::records::StoredCard;
    use crate::views::rows::{Criteria, LiveRun};

    fn at(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, day, 10, 0, 0).unwrap()
    }

    fn run(role: Role, leased: bool) -> LiveRun {
        LiveRun {
            role,
            leased_by: leased.then(|| "worker".to_owned()),
            step: None,
            plan_step: None,
            silent_ms: None,
        }
    }

    fn card(kind: CardKind, reason: &str) -> StoredCard {
        StoredCard {
            shown: Card {
                card: kind,
                reason: reason.to_owned(),
                options: Vec::new(),
                text: None,
                suggestion: None,
            },
            seq: 1,
        }
    }

    fn base(record_id: i64) -> TicketRow {
        TicketRow {
            record_id,
            product_id: 1,
            product_name: "Shop".to_owned(),
            repo: "acme/shop".to_owned(),
            number: record_id,
            stage: Stage::Build,
            waiting_on: WaitingOn::Agents,
            rank: 1.0,
            card: None,
            parked: None,
            title: format!("#{record_id}"),
            entered_at: at(1),
            verify_rounds: 0,
            reporter_round: None,
            question_drafted: false,
            ended: None,
            closed_as: None,
            criteria: Criteria { met: 0, total: 0 },
            adopted: None,
            ended_at: None,
            kind: "bug".to_owned(),
            reporter: "someone".to_owned(),
            created_at: at(1),
            changed_at: at(1),
            plan_steps: 0,
            moves: Vec::new(),
            run: Some(run(Role::Builder, true)),
            no_session: None,
        }
    }

    fn word(patch: impl FnOnce(&mut TicketRow), mine: bool) -> String {
        let mut row = base(1);
        patch(&mut row);
        request_status(&row, mine).word
    }

    fn waiting(row: &mut TicketRow) {
        row.stage = Stage::Intake;
        row.waiting_on = WaitingOn::Reporter;
        row.run = None;
    }

    #[test]
    fn the_status_word_of_each_state() {
        type Patch = fn(&mut TicketRow);
        let cases: Vec<(&str, Patch, &str)> = vec![
            (
                "intake, being read",
                |r| r.stage = Stage::Intake,
                "Received",
            ),
            (
                "intake, queued",
                |r| {
                    r.stage = Stage::Intake;
                    r.run = Some(run(Role::Builder, false));
                },
                "Received",
            ),
            (
                "intake, drafting a question",
                |r| {
                    waiting(r);
                    r.question_drafted = true;
                },
                "Received",
            ),
            ("intake, asked the reporter", waiting, "Waiting for you"),
            (
                "brief, being written",
                |r| r.stage = Stage::Brief,
                "In progress",
            ),
            (
                "brief, waiting",
                |r| {
                    r.stage = Stage::Brief;
                    r.waiting_on = WaitingOn::Owner;
                    r.card = Some(card(CardKind::Brief, "r"));
                    r.run = None;
                },
                "Plan waiting for approval",
            ),
            ("build", |_| {}, "In progress"),
            (
                "build, queued",
                |r| r.run = Some(run(Role::Builder, false)),
                "In progress",
            ),
            (
                "verify, reviewing",
                |r| {
                    r.stage = Stage::Verify;
                    r.run = Some(run(Role::Reviewer, true));
                },
                "In progress",
            ),
            (
                "verify, waiting for checks",
                |r| {
                    r.stage = Stage::Verify;
                    r.run = None;
                },
                "In progress",
            ),
            (
                "ship, waiting for deploy",
                |r| {
                    r.stage = Stage::Ship;
                    r.run = None;
                },
                "In progress",
            ),
            (
                "result card",
                |r| {
                    r.stage = Stage::Verify;
                    r.waiting_on = WaitingOn::Owner;
                    r.card = Some(card(CardKind::Result, "r"));
                    r.run = None;
                },
                "Ready to try",
            ),
            (
                "stuck, with the Bauherr",
                |r| {
                    r.waiting_on = WaitingOn::Owner;
                    r.card = Some(card(CardKind::Question, "failed-runs"));
                    r.run = None;
                },
                "In progress",
            ),
            (
                "waiting on the author",
                |r| {
                    r.waiting_on = WaitingOn::Author;
                    r.run = None;
                },
                "In progress",
            ),
            (
                "parked",
                |r| {
                    r.parked = Some("limit reached".to_owned());
                    r.waiting_on = WaitingOn::Nobody;
                    r.run = None;
                },
                "In progress",
            ),
            (
                "accepted",
                |r| {
                    r.stage = Stage::Done;
                    r.ended = Some(Ended::Accepted);
                    r.run = None;
                },
                "Live",
            ),
            (
                "closed without a reason",
                |r| {
                    r.stage = Stage::Done;
                    r.ended = Some(Ended::Closed);
                    r.run = None;
                },
                "Closed",
            ),
        ];
        for (name, patch, expected) in cases {
            assert_eq!(word(patch, true), expected, "{name}");
        }
    }

    #[test]
    fn a_closed_request_names_why() {
        let cases = [
            (Closed::Answered, "Closed: answered"),
            (Closed::NotABug, "Closed: not a bug"),
            (Closed::Duplicate, "Closed: duplicate"),
            (Closed::NotPlanned, "Closed: not planned"),
            (Closed::Discarded, "Closed: discarded"),
            (Closed::ClosedOnForge, "Closed: closed in the issue tracker"),
            (Closed::Archived, "Closed: archived"),
        ];
        for (closed_as, expected) in cases {
            let said = word(
                |r| {
                    r.stage = Stage::Done;
                    r.ended = Some(Ended::Closed);
                    r.closed_as = Some(closed_as);
                    r.run = None;
                },
                true,
            );
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn each_status_has_its_bucket_tone_and_mark() {
        let mut row = base(1);
        let open = request_status(&row, false);
        assert_eq!(
            (open.bucket, open.tone, open.mark),
            (
                RequestBucket::Open,
                RequestTone::Accent,
                RequestMark::Working
            )
        );
        row.ended = Some(Ended::Accepted);
        let live = request_status(&row, false);
        assert_eq!(
            (live.bucket, live.tone, live.mark),
            (RequestBucket::Live, RequestTone::Ok, RequestMark::Done)
        );
        row.ended = Some(Ended::Closed);
        let closed = request_status(&row, false);
        assert_eq!(
            (closed.bucket, closed.tone, closed.mark),
            (
                RequestBucket::Closed,
                RequestTone::Neutral,
                RequestMark::Closed
            )
        );
        let mut asked = base(2);
        waiting(&mut asked);
        let status = request_status(&asked, true);
        assert_eq!(
            (status.tone, status.mark),
            (RequestTone::Warn, RequestMark::Attention)
        );
    }

    #[test]
    fn waiting_for_you_is_said_only_to_the_creator() {
        assert_eq!(word(waiting, true), "Waiting for you");
        assert_eq!(word(waiting, false), "Waiting for the requester");
    }

    #[test]
    fn the_list_marks_requests_by_forge_login_or_by_what_the_viewer_sent() {
        let mut first = base(1);
        first.reporter = "Me-Login".to_owned();
        let mut second = base(2);
        second.stage = Stage::Done;
        second.ended = Some(Ended::Accepted);
        second.run = None;
        let mut third = base(3);
        third.reporter = "me-login".to_owned();
        third.ended = Some(Ended::Closed);
        let rows = [first, second, third];
        let mine = |viewer: &Viewer| -> Vec<i64> {
            list_requests(&rows, viewer)
                .iter()
                .filter(|entry| entry.mine)
                .map(|entry| entry.row.record_id)
                .collect()
        };
        let by_login = |logins: &[&str], sent: &[i64]| Viewer {
            forge_logins: logins.iter().map(|login| (*login).to_owned()).collect(),
            sent_record_ids: sent.to_vec(),
        };
        assert_eq!(mine(&by_login(&["me-login"], &[])), [1, 3]);
        assert_eq!(mine(&by_login(&["someone"], &[])), [2]);
        assert_eq!(mine(&by_login(&[], &[2])), [2]);
        assert_eq!(mine(&Viewer::default()), Vec::<i64>::new());
    }

    #[test]
    fn the_list_is_newest_change_first() {
        let mut older = base(1);
        older.changed_at = at(1);
        let mut newest = base(2);
        newest.changed_at = at(3);
        let mut middle = base(3);
        middle.changed_at = at(2);
        let listed: Vec<i64> = list_requests(&[older, newest, middle], &Viewer::default())
            .iter()
            .map(|entry| entry.row.record_id)
            .collect();
        assert_eq!(listed, [2, 3, 1]);
    }
}
