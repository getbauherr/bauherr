//! The opening of a Retro: the figures of its range, how they moved, and the tickets far off.

use std::collections::HashMap;

use super::schema::{Counts, Opening, OpeningFigure, OpeningTicket};
use crate::insights::figures::{FIGURE_KEYS, FigureKey};
use crate::insights::outliers::TicketMetric;
use crate::insights::report::RangeReport;

pub const SHOWN_FIGURES: [FigureKey; 9] = [
    FigureKey::TicketsAccepted,
    FigureKey::FirstTryShare,
    FigureKey::SendBacks,
    FigureKey::VerifyRoundsPerTicket,
    FigureKey::FailedRuns,
    FigureKey::Questions,
    FigureKey::SecondsToAccepted,
    FigureKey::CostUsd,
    FigureKey::CorrectionsCameBack,
];

/// How many earlier Retros a figure's history reaches back.
pub const HISTORY_POINTS: usize = 4;

const fn off_label(metric: TicketMetric) -> &'static str {
    match metric {
        TicketMetric::VerifyRounds => "Many verify rounds",
        TicketMetric::SendBacks => "Sent back often",
        TicketMetric::FailedRuns => "Failed runs",
        TicketMetric::Questions => "Many questions",
    }
}

fn far_off_of(report: &RangeReport, titles: &HashMap<i64, String>) -> Vec<OpeningTicket> {
    let mut grouped: Vec<OpeningTicket> = Vec::new();
    for found in &report.far_off_tickets {
        let Some(ticket) = report
            .tickets
            .iter()
            .find(|ticket| ticket.record_id == found.record_id)
        else {
            continue;
        };
        let at = grouped
            .iter()
            .position(|entry| entry.record_id == found.record_id)
            .unwrap_or_else(|| {
                grouped.push(OpeningTicket {
                    record_id: found.record_id,
                    title: titles
                        .get(&found.record_id)
                        .cloned()
                        .unwrap_or_else(|| format!("Ticket {}", found.record_id)),
                    verify_rounds: ticket.verify_rounds,
                    send_backs: ticket.send_backs,
                    failed_runs: ticket.failed_runs,
                    questions: ticket.questions,
                    off: Vec::new(),
                });
                grouped.len() - 1
            });
        grouped[at].off.push(off_label(found.metric).to_owned());
    }
    grouped
}

/// The opening of a Retro. `runs` is how many runs the tickets had; `earlier` holds the openings
/// of the product's earlier Retros, newest first, `None` for one without opening.
#[allow(clippy::implicit_hasher)]
pub fn build_opening(
    report: &RangeReport,
    titles: &HashMap<i64, String>,
    runs: i64,
    earlier: &[Option<Opening>],
) -> Opening {
    let history: Vec<&Option<Opening>> = earlier.iter().take(HISTORY_POINTS).rev().collect();
    let figures = SHOWN_FIGURES
        .iter()
        .map(|key| {
            let at = FIGURE_KEYS
                .iter()
                .position(|other| other == key)
                .unwrap_or(0);
            let figure = report.figures[at];
            let mut points: Vec<Option<f64>> = history
                .iter()
                .map(|opening| {
                    opening
                        .as_ref()?
                        .figures
                        .iter()
                        .find(|shown| shown.key == key.as_str())?
                        .value
                })
                .collect();
            points.push(figure.value);
            OpeningFigure {
                key: key.as_str().to_owned(),
                value: figure.value,
                previous: figure.previous,
                history: points,
                far_off: report.far_off_figures.contains(key),
            }
        })
        .collect();
    Opening {
        counts: Counts {
            accepted: i64::try_from(report.tickets.len()).unwrap_or(i64::MAX),
            runs,
            questions: report.tickets.iter().map(|ticket| ticket.questions).sum(),
        },
        figures,
        tickets: far_off_of(report, titles),
    }
}
