//! What is far off: figures above twice their usual value, tickets above the rest of their range.

use super::figures::{FIGURE_KEYS, FigureKey, Figures, TicketFacts, median};
use crate::limits::read::words;

pub const FIGURE_FACTOR: f64 = 2.0;
pub const TICKET_MARGIN: i64 = 1;
pub const TICKET_PERCENTILE: f64 = 0.9;
pub const MIN_OTHER_TICKETS: usize = 3;

words! {
    pub enum TicketMetric {
        VerifyRounds = "verifyRounds",
        SendBacks = "sendBacks",
        FailedRuns = "failedRuns",
        Questions = "questions",
    }
}

pub const TICKET_METRICS: [TicketMetric; 4] = [
    TicketMetric::VerifyRounds,
    TicketMetric::SendBacks,
    TicketMetric::FailedRuns,
    TicketMetric::Questions,
];

impl TicketMetric {
    pub const fn of(self, ticket: &TicketFacts) -> i64 {
        match self {
            Self::VerifyRounds => ticket.verify_rounds,
            Self::SendBacks => ticket.send_backs,
            Self::FailedRuns => ticket.failed_runs,
            Self::Questions => ticket.questions,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FarOffTicket {
    pub record_id: i64,
    pub metric: TicketMetric,
    pub value: i64,
    pub limit: i64,
}

/// Whether `value` is above twice the median of the earlier values that exist, and that is above zero.
pub fn is_figure_far_off(value: Option<f64>, earlier: &[Option<f64>]) -> bool {
    let known: Vec<f64> = earlier.iter().flatten().copied().collect();
    match (value, median(&known)) {
        (Some(value), Some(reference)) => reference > 0.0 && value > FIGURE_FACTOR * reference,
        _ => false,
    }
}

pub fn far_off_figures(current: &Figures, earlier: &[Figures]) -> Vec<FigureKey> {
    FIGURE_KEYS
        .into_iter()
        .filter(|key| {
            let values: Vec<Option<f64>> =
                earlier.iter().map(|figures| figures.get(*key)).collect();
            is_figure_far_off(current.get(*key), &values)
        })
        .collect()
}

fn percentile(values: &[i64], share: f64) -> i64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let rank = (share * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.saturating_sub(1)).copied().unwrap_or(0)
}

/// The tickets far above the other tickets of their range, per metric, in ticket order.
pub fn far_off_tickets(tickets: &[TicketFacts]) -> Vec<FarOffTicket> {
    let mut found = Vec::new();
    for metric in TICKET_METRICS {
        for (at, ticket) in tickets.iter().enumerate() {
            let others: Vec<i64> = tickets
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != at)
                .map(|(_, other)| metric.of(other))
                .collect();
            if others.len() < MIN_OTHER_TICKETS {
                continue;
            }
            let limit = percentile(&others, TICKET_PERCENTILE) + TICKET_MARGIN;
            if metric.of(ticket) > limit {
                found.push(FarOffTicket {
                    record_id: ticket.record_id,
                    metric,
                    value: metric.of(ticket),
                    limit,
                });
            }
        }
    }
    found
}
