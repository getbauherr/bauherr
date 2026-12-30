//! The facts of an accepted ticket and the figures of a range, as pure arithmetic.

use chrono::{DateTime, Utc};

use super::range::Range;
use crate::limits::read::words;

/// The events that accept a ticket.
pub const ACCEPTING: [&str; 2] = ["result.accepted", "ticket.done-elsewhere"];

words! {
    pub enum Axis {
        Spec = "spec",
        Standards = "standards",
        Security = "security",
    }
}

words! {
    pub enum FigureKey {
        TicketsAccepted = "ticketsAccepted",
        FirstTryShare = "firstTryShare",
        SendBacks = "sendBacks",
        VerifyRoundsPerTicket = "verifyRoundsPerTicket",
        FailedRuns = "failedRuns",
        Questions = "questions",
        SecondsToAccepted = "secondsToAccepted",
        CostUsd = "costUsd",
        FindingsSpec = "findingsSpec",
        FindingsStandards = "findingsStandards",
        FindingsSecurity = "findingsSecurity",
        CorrectionsCameBack = "correctionsCameBack",
    }
}

pub const FIGURE_KEYS: [FigureKey; 12] = [
    FigureKey::TicketsAccepted,
    FigureKey::FirstTryShare,
    FigureKey::SendBacks,
    FigureKey::VerifyRoundsPerTicket,
    FigureKey::FailedRuns,
    FigureKey::Questions,
    FigureKey::SecondsToAccepted,
    FigureKey::CostUsd,
    FigureKey::FindingsSpec,
    FigureKey::FindingsStandards,
    FigureKey::FindingsSecurity,
    FigureKey::CorrectionsCameBack,
];

/// One value per figure, in the order of `FIGURE_KEYS`; `None` where the range has no tickets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figures(pub [Option<f64>; 12]);

impl Figures {
    pub fn get(&self, key: FigureKey) -> Option<f64> {
        let at = FIGURE_KEYS.iter().position(|other| *other == key)?;
        self.0[at]
    }
}

/// A figure with the value of the range before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figure {
    pub value: Option<f64>,
    pub previous: Option<f64>,
}

/// An event as the figures see it.
#[derive(Debug, Clone, Copy)]
pub struct EventAt<'a> {
    pub kind: &'a str,
    pub at: DateTime<Utc>,
}

/// A stage run as the figures see it; `cost_usd` counts only when the gateway measured it.
#[derive(Debug, Clone, Copy)]
pub struct RunFact<'a> {
    pub status: &'a str,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TicketFacts {
    pub record_id: i64,
    pub done_at: DateTime<Utc>,
    pub send_backs: i64,
    pub verify_rounds: i64,
    pub failed_runs: i64,
    pub questions: i64,
    pub seconds: f64,
    pub cost_usd: f64,
    pub findings: [i64; 3],
}

/// The corrections of a ticket that came back: verify rounds after the first.
pub fn came_back_of(verify_rounds: i64) -> i64 {
    (verify_rounds - 1).max(0)
}

fn tally(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

fn count(events: &[EventAt<'_>], kind: &str) -> i64 {
    tally(events.iter().filter(|event| event.kind == kind).count())
}

/// When the ticket was accepted, `None` when it is not accepted now: the last accepting event
/// counts unless a send-back came after it or the ticket was last closed.
pub fn accepted_at(events: &[EventAt<'_>]) -> Option<DateTime<Utc>> {
    let accepted = events
        .iter()
        .rposition(|event| ACCEPTING.contains(&event.kind))?;
    if events[accepted + 1..]
        .iter()
        .any(|event| event.kind == "result.sent-back")
    {
        return None;
    }
    let closing = events
        .iter()
        .rfind(|event| matches!(event.kind, "ticket.closed" | "ticket.restored"));
    match closing {
        Some(event) if event.kind == "ticket.closed" => None,
        _ => Some(events[accepted].at),
    }
}

fn brief_start(events: &[EventAt<'_>]) -> Option<DateTime<Utc>> {
    events
        .iter()
        .find(|event| event.kind == "intake.accepted")
        .or_else(|| events.first())
        .map(|event| event.at)
}

/// The facts of one ticket, `None` when it is not accepted. `events` are in order of their ids.
pub fn ticket_of(
    record_id: i64,
    events: &[EventAt<'_>],
    runs: &[RunFact<'_>],
    axes: &[Axis],
) -> Option<TicketFacts> {
    let done_at = accepted_at(events)?;
    let start = brief_start(events)?;
    let axis = |wanted: Axis| tally(axes.iter().filter(|axis| **axis == wanted).count());
    #[allow(clippy::cast_precision_loss)]
    let seconds = ((done_at - start).num_milliseconds() as f64 / 1000.0).max(0.0);
    Some(TicketFacts {
        record_id,
        done_at,
        send_backs: count(events, "result.sent-back"),
        verify_rounds: count(events, "verify.changes"),
        failed_runs: tally(runs.iter().filter(|run| run.status == "failed").count()),
        questions: count(events, "question.asked"),
        seconds,
        cost_usd: runs
            .iter()
            .fold(0.0, |total, run| total + run.cost_usd.unwrap_or(0.0)),
        findings: [
            axis(Axis::Spec),
            axis(Axis::Standards),
            axis(Axis::Security),
        ],
    })
}

/// A ticket counts in a range when it was accepted in `[from, to)`.
pub fn counts_in(ticket: &TicketFacts, range: Range) -> bool {
    range.from <= ticket.done_at && ticket.done_at < range.to
}

/// The middle value; the mean of the two middle ones for an even count.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    })
}

#[allow(clippy::cast_precision_loss)]
pub fn figures_of(tickets: &[TicketFacts]) -> Figures {
    let n = tickets.len();
    let sum = |pick: &dyn Fn(&TicketFacts) -> f64| {
        tickets
            .iter()
            .map(pick)
            .fold(0.0, |total, value| total + value)
    };
    let total = |pick: fn(&TicketFacts) -> i64| Some(sum(&|ticket| pick(ticket) as f64));
    let mean = |pick: &dyn Fn(&TicketFacts) -> f64| (n > 0).then(|| sum(pick) / n as f64);
    let seconds: Vec<f64> = tickets.iter().map(|ticket| ticket.seconds).collect();
    Figures([
        Some(n as f64),
        mean(&|ticket| f64::from(u8::from(ticket.send_backs == 0))),
        total(|ticket| ticket.send_backs),
        mean(&|ticket| ticket.verify_rounds as f64),
        total(|ticket| ticket.failed_runs),
        total(|ticket| ticket.questions),
        median(&seconds),
        Some(sum(&|ticket| ticket.cost_usd)),
        total(|ticket| ticket.findings[0]),
        total(|ticket| ticket.findings[1]),
        total(|ticket| ticket.findings[2]),
        total(|ticket| came_back_of(ticket.verify_rounds)),
    ])
}

/// The figures of a range with those of the range before; `previous` is `None` when that had no tickets.
pub fn range_figures(tickets: &[TicketFacts], before: &[TicketFacts]) -> [Figure; 12] {
    let value = figures_of(tickets);
    let previous = figures_of(before);
    std::array::from_fn(|at| Figure {
        value: value.0[at],
        previous: if before.is_empty() {
            None
        } else {
            previous.0[at]
        },
    })
}
