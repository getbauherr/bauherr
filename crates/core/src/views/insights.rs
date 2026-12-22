//! The time summary of done tickets: medians, shares and the largest wait.

use serde::Serialize;
use ts_rs::TS;

use crate::events::Stage;
use crate::limits::read::words;

use super::time_split::{PARTS, Part, Split, Stay, TicketTime};
use super::ts::ts_words;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StageTime {
    pub stage: Stage,
    pub stays: usize,
    pub seconds: f64,
    pub split: Split,
}

words! {
    pub enum Wait {
        You = "you",
        Ci = "ci",
        Queued = "queued",
    }
}

ts_words!(Wait);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LargestWait {
    pub part: Wait,
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TimeSummary {
    pub done: usize,
    pub median_seconds: Option<f64>,
    pub verify_rounds_per_ticket: Option<f64>,
    pub verify_rounds_median: Option<f64>,
    pub more_than_one_round_share: Option<f64>,
    pub sent_back_share: Option<f64>,
    pub stages: Vec<StageTime>,
    pub largest_wait: Option<LargestWait>,
    pub sentence: Option<String>,
}

const WORKING_STAGES: [Stage; 5] = [
    Stage::Intake,
    Stage::Brief,
    Stage::Build,
    Stage::Verify,
    Stage::Ship,
];
const WAITS: [Wait; 3] = [Wait::You, Wait::Ci, Wait::Queued];

const fn part_of(wait: Wait) -> Part {
    match wait {
        Wait::You => Part::You,
        Wait::Ci => Part::Ci,
        Wait::Queued => Part::Queued,
    }
}

/// Middle value; the mean of the two middle ones for an even count; `None` for no values.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[middle])
    } else {
        Some(f64::midpoint(sorted[middle - 1], sorted[middle]))
    }
}

#[allow(clippy::cast_precision_loss)]
pub fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn label(stage: Stage) -> String {
    let word = stage.as_str();
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[allow(clippy::cast_precision_loss)]
fn stage_time(stage: Stage, stays: &[&Stay]) -> StageTime {
    let total: f64 = stays.iter().map(|stay| stay.seconds).sum();
    let seconds = median(&stays.iter().map(|stay| stay.seconds).collect::<Vec<_>>()).unwrap_or(0.0);
    let mut split = Split::default();
    for part in PARTS {
        let share: f64 = stays.iter().map(|stay| stay.split.get(part)).sum();
        *split.slot(part) = if total == 0.0 {
            0.0
        } else {
            seconds * share / total
        };
    }
    StageTime {
        stage,
        stays: stays.len(),
        seconds,
        split,
    }
}

fn largest_wait_of(stays: &[Stay]) -> Option<LargestWait> {
    let mut best: Option<(LargestWait, f64)> = None;
    for stage in WORKING_STAGES {
        for wait in WAITS {
            let seconds: f64 = stays
                .iter()
                .filter(|stay| stay.stage == stage)
                .map(|stay| stay.split.get(part_of(wait)))
                .sum();
            if seconds > best.map_or(0.0, |(_, best)| best) {
                best = Some((LargestWait { part: wait, stage }, seconds));
            }
        }
    }
    best.map(|(wait, _)| wait)
}

pub fn sentence_of(wait: Option<LargestWait>) -> Option<String> {
    wait.map(|wait| {
        let name = match wait.part {
            Wait::You => "Waiting on you",
            Wait::Ci => "Waiting on CI",
            Wait::Queued => "Queued with no agent",
        };
        format!("{name} is the largest share in {}.", label(wait.stage))
    })
}

#[allow(clippy::cast_precision_loss)]
fn share(tickets: &[TicketTime], holds: impl Fn(&TicketTime) -> bool) -> Option<f64> {
    mean(
        &tickets
            .iter()
            .map(|ticket| f64::from(u8::from(holds(ticket))))
            .collect::<Vec<_>>(),
    )
}

#[allow(clippy::cast_precision_loss)]
pub fn summarize(tickets: &[TicketTime]) -> TimeSummary {
    let stays: Vec<Stay> = tickets
        .iter()
        .flat_map(|ticket| ticket.stays.clone())
        .collect();
    let largest_wait = largest_wait_of(&stays);
    let rounds: Vec<f64> = tickets
        .iter()
        .map(|ticket| ticket.verify_rounds as f64)
        .collect();
    TimeSummary {
        done: tickets.len(),
        median_seconds: median(
            &tickets
                .iter()
                .map(|ticket| ticket.seconds)
                .collect::<Vec<_>>(),
        ),
        verify_rounds_per_ticket: mean(&rounds),
        verify_rounds_median: median(&rounds),
        more_than_one_round_share: share(tickets, |ticket| ticket.verify_rounds > 1),
        sent_back_share: share(tickets, |ticket| ticket.sent_back > 0),
        stages: WORKING_STAGES
            .iter()
            .map(|stage| {
                let of_stage: Vec<&Stay> =
                    stays.iter().filter(|stay| stay.stage == *stage).collect();
                stage_time(*stage, &of_stage)
            })
            .filter(|row| row.stays > 0)
            .collect(),
        largest_wait,
        sentence: sentence_of(largest_wait),
    }
}
