//! Where a ticket's time went: per stage, how much the agent worked, how long it waited on you, on CI, or in the queue.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::events::{AppEvent, ApprovedBy, EventType, Stage};
use crate::fold::reduce;
use crate::limits::read::words;
use crate::state::{BriefState, Checks, FoldOptions, State};

use super::fsum;
use super::iso::iso;
use super::stages::ACCEPTING_EVENTS;
use super::ts::ts_words;

words! {
    pub enum Part {
        Agent = "agent",
        You = "you",
        Ci = "ci",
        Queued = "queued",
    }
}

ts_words!(Part);

pub const PARTS: [Part; 4] = [Part::Agent, Part::You, Part::Ci, Part::Queued];

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, TS)]
#[ts(export)]
pub struct Split {
    pub agent: f64,
    pub you: f64,
    pub ci: f64,
    pub queued: f64,
}

impl Split {
    pub const fn get(&self, part: Part) -> f64 {
        match part {
            Part::Agent => self.agent,
            Part::You => self.you,
            Part::Ci => self.ci,
            Part::Queued => self.queued,
        }
    }

    pub const fn slot(&mut self, part: Part) -> &mut f64 {
        match part {
            Part::Agent => &mut self.agent,
            Part::You => &mut self.you,
            Part::Ci => &mut self.ci,
            Part::Queued => &mut self.queued,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Stay {
    pub stage: Stage,
    pub seconds: f64,
    pub split: Split,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketTime {
    pub created_at: String,
    pub done_at: Option<String>,
    pub closed: bool,
    pub seconds: f64,
    pub stays: Vec<Stay>,
    pub you: f64,
    pub verify_rounds: usize,
    pub sent_back: usize,
    pub briefs_changed: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimedEvent {
    pub event: AppEvent,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedRun {
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

struct Step<'a> {
    from: i64,
    state: State,
    next: Option<&'a AppEvent>,
}

const fn is_deploying(kind: EventType) -> bool {
    matches!(kind, EventType::ShipDeployed | EventType::ShipDeployStalled)
}

fn count(events: &[TimedEvent], kind: EventType) -> usize {
    events
        .iter()
        .filter(|entry| entry.event.kind() == kind)
        .count()
}

/// When the ticket was accepted, unless it was closed or sent back after.
pub fn done_at_of(events: &[TimedEvent], closed: bool) -> Option<DateTime<Utc>> {
    if closed {
        return None;
    }
    let accepted = events
        .iter()
        .rposition(|entry| ACCEPTING_EVENTS.contains(&entry.event.kind()))?;
    let sent_back = events
        .iter()
        .rposition(|entry| entry.event.kind() == EventType::ResultSentBack);
    if sent_back.is_some_and(|sent| sent > accepted) {
        return None;
    }
    Some(events[accepted].at)
}

fn steps_of(created_at: DateTime<Utc>, events: &[TimedEvent]) -> (Vec<Step<'_>>, State) {
    let options = FoldOptions::default();
    let mut state = State::default();
    let mut steps = vec![Step {
        from: created_at.timestamp_millis(),
        state: state.clone(),
        next: events.first().map(|entry| &entry.event),
    }];
    for (index, entry) in events.iter().enumerate() {
        state = reduce(&state, &entry.event, options);
        steps.push(Step {
            from: entry.at.timestamp_millis(),
            state: state.clone(),
            next: events.get(index + 1).map(|next| &next.event),
        });
    }
    (steps, state)
}

fn result_wait(state: &State, deploys: bool) -> Option<Part> {
    if state.accepted {
        None
    } else if state.adopted {
        Some(Part::You)
    } else if !state.merged {
        None
    } else if deploys && !state.deployed {
        Some(Part::Ci)
    } else {
        Some(Part::You)
    }
}

fn brief_wait(state: &State, next: Option<&AppEvent>) -> Option<Part> {
    let by_rule = matches!(
        next,
        Some(AppEvent::BriefApproved {
            by: ApprovedBy::Rule
        })
    );
    (state.brief == BriefState::Submitted && state.note.is_none() && !by_rule).then_some(Part::You)
}

fn verify_wait(state: &State) -> Option<Part> {
    let reviewed = state
        .patch
        .as_ref()
        .is_some_and(|patch| state.reviewed.as_deref() == Some(patch.id.as_str()));
    (reviewed && state.checks == Checks::Pending).then_some(Part::Ci)
}

fn wait_of(state: &State, next: Option<&AppEvent>, deploys: bool) -> Option<Part> {
    if state.closed.is_some() || state.stage == Stage::Done {
        None
    } else if state.card.is_some() {
        Some(Part::You)
    } else {
        match state.stage {
            Stage::Brief => brief_wait(state, next),
            Stage::Verify => verify_wait(state),
            Stage::Ship => result_wait(state, deploys),
            _ => None,
        }
    }
}

fn within(from: Option<i64>, at: i64, until: i64) -> bool {
    from.is_some_and(|from| from <= at && at < until)
}

fn run_kind(runs: &[TimedRun], at: i64, end: i64) -> Option<Part> {
    let kinds: Vec<Option<Part>> = runs
        .iter()
        .map(|run| {
            let claimed = run.started_at.map(|started| started.timestamp_millis());
            let over = run
                .finished_at
                .map_or(end, |finished| finished.timestamp_millis());
            if within(claimed, at, over) {
                Some(Part::Agent)
            } else if within(
                Some(run.created_at.timestamp_millis()),
                at,
                claimed.unwrap_or(over),
            ) {
                Some(Part::Queued)
            } else {
                None
            }
        })
        .collect();
    if kinds.contains(&Some(Part::Agent)) {
        Some(Part::Agent)
    } else if kinds.contains(&Some(Part::Queued)) {
        Some(Part::Queued)
    } else {
        None
    }
}

fn points(steps: &[Step], runs: &[TimedRun], start: i64, end: i64) -> Vec<i64> {
    let mut raw = vec![start, end];
    raw.extend(steps.iter().map(|step| step.from));
    for run in runs {
        raw.push(run.created_at.timestamp_millis());
        raw.push(run.started_at.map_or(0, |at| at.timestamp_millis()));
        raw.push(run.finished_at.map_or(0, |at| at.timestamp_millis()));
    }
    raw.retain(|time| *time >= start && *time <= end);
    raw.sort_unstable();
    raw.dedup();
    raw
}

fn add_stay(stays: &mut Vec<Stay>, stage: Stage, seconds: f64, part: Option<Part>) {
    if stays.last().is_none_or(|last| last.stage != stage) {
        stays.push(Stay {
            stage,
            seconds: 0.0,
            split: Split::default(),
        });
    }
    if let Some(stay) = stays.last_mut() {
        stay.seconds += seconds;
        if let Some(part) = part {
            *stay.split.slot(part) += seconds;
        }
    }
}

/// The time of one ticket, from its creation to acceptance, closing or `now`.
#[allow(clippy::cast_precision_loss)]
pub fn time_of(
    created_at: DateTime<Utc>,
    events: &[TimedEvent],
    runs: &[TimedRun],
    now: DateTime<Utc>,
) -> TicketTime {
    let (steps, last) = steps_of(created_at, events);
    let closed = last.closed.is_some();
    let done_at = done_at_of(events, closed);
    let closed_at = closed.then(|| events.last().map_or(now, |entry| entry.at));
    let start = created_at.timestamp_millis();
    let end = start.max(done_at.or(closed_at).unwrap_or(now).timestamp_millis());
    let deploys = events.iter().any(|entry| is_deploying(entry.event.kind()));
    let marks = points(&steps, runs, start, end);
    let mut stays: Vec<Stay> = Vec::new();
    for pair in marks.windows(2) {
        let from = pair[0];
        let Some(step) = steps.iter().rfind(|step| step.from <= from) else {
            continue;
        };
        if step.state.stage == Stage::Done {
            continue;
        }
        let part = run_kind(runs, from, end).or_else(|| wait_of(&step.state, step.next, deploys));
        add_stay(
            &mut stays,
            step.state.stage,
            (pair[1] - from) as f64 / 1000.0,
            part,
        );
    }
    TicketTime {
        created_at: iso(&created_at),
        done_at: done_at.as_ref().map(iso),
        closed,
        seconds: (end - start) as f64 / 1000.0,
        you: fsum(stays.iter().map(|stay| stay.split.you)),
        stays,
        verify_rounds: count(events, EventType::VerifyChanges),
        sent_back: count(events, EventType::ResultSentBack),
        briefs_changed: count(events, EventType::BriefChangesRequested),
    }
}
