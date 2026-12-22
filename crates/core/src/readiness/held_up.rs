use crate::events::Stage;

pub const HELD_UP_DAYS: i64 = 30;

/// How long a Ticket must wait on checks before the wait counts as held up.
pub const NOT_STARTED_AFTER_MS: i64 = 60 * 60_000;

/// One stay of a Ticket in a stage, with the seconds of it spent on checks and queued.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stay {
    pub stage: Stage,
    pub ci: f64,
    pub queued: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Held {
    pub tickets: usize,
    pub seconds: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeldUp {
    pub tickets: usize,
    pub seconds: f64,
    pub checks: Held,
    pub queued: Held,
}

#[allow(clippy::cast_precision_loss)]
fn checks_seconds(stays: &[Stay]) -> f64 {
    stays
        .iter()
        .filter(|stay| {
            stay.stage == Stage::Verify && stay.ci * 1000.0 > NOT_STARTED_AFTER_MS as f64
        })
        .map(|stay| stay.ci)
        .fold(0.0, |sum, ci| sum + ci)
}

fn queued_seconds(stays: &[Stay]) -> f64 {
    stays.iter().fold(0.0, |sum, stay| sum + stay.queued)
}

fn held(seconds: &[f64]) -> Held {
    Held {
        tickets: seconds.iter().filter(|value| **value > 0.0).count(),
        seconds: seconds.iter().fold(0.0, |sum, value| sum + value),
    }
}

/// What checks and queueing held up, over the stays of each finished Ticket.
pub fn held_up(tickets: &[Vec<Stay>]) -> HeldUp {
    let checks: Vec<f64> = tickets.iter().map(|stays| checks_seconds(stays)).collect();
    let queued: Vec<f64> = tickets.iter().map(|stays| queued_seconds(stays)).collect();
    let both: Vec<f64> = checks.iter().zip(&queued).map(|(c, q)| c + q).collect();
    let all = held(&both);
    HeldUp {
        tickets: all.tickets,
        seconds: all.seconds,
        checks: held(&checks),
        queued: held(&queued),
    }
}
