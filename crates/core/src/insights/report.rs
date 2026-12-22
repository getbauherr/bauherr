//! A range with its figures and what is far off, judged against the three ranges before it.

use super::figures::{Figure, Figures, TicketFacts, figures_of, range_figures};
use super::outliers::{FarOffTicket, far_off_figures, far_off_tickets};
use super::range::{Range, previous_range};
use crate::insights::figures::FigureKey;

pub const HISTORY_RANGES: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct RangeReport {
    pub range: Range,
    pub tickets: Vec<TicketFacts>,
    pub figures: [Figure; 12],
    pub far_off_figures: Vec<FigureKey>,
    pub far_off_tickets: Vec<FarOffTicket>,
}

/// The ranges the report compares with, nearest first.
pub fn earlier_ranges(range: Range) -> [Range; HISTORY_RANGES] {
    let mut at = range;
    std::array::from_fn(|_| {
        at = previous_range(at);
        at
    })
}

/// The report of a range. `earlier` holds the tickets of `earlier_ranges`, in the same order; the
/// first is the range directly before, which the figures compare with. Ranges without tickets
/// are not compared with.
pub fn range_report(
    range: Range,
    tickets: Vec<TicketFacts>,
    earlier: &[Vec<TicketFacts>],
) -> RangeReport {
    let history: Vec<Figures> = earlier
        .iter()
        .filter(|tickets| !tickets.is_empty())
        .map(|tickets| figures_of(tickets))
        .collect();
    RangeReport {
        range,
        figures: range_figures(&tickets, earlier.first().map_or(&[], Vec::as_slice)),
        far_off_figures: far_off_figures(&figures_of(&tickets), &history),
        far_off_tickets: far_off_tickets(&tickets),
        tickets,
    }
}
