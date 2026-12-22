//! How a run is doing, in one word and one sentence.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::limits::read::words;
use crate::runs::schema::RunStatus;

use super::stages::{AGENT_SILENCE_MS, MINUTE_MS};
use super::ts::ts_words;

words! {
    pub enum HealthWord {
        Working = "Working",
        WaitingForSession = "Waiting for a session",
        Stuck = "Stuck",
        Failed = "Failed",
        Finished = "Finished",
    }
}

words! {
    pub enum HealthAction {
        Connect = "connect",
        Ticket = "ticket",
    }
}

ts_words!(HealthWord, HealthAction);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RunHealth {
    pub word: HealthWord,
    pub sentence: String,
    pub action: Option<HealthAction>,
}

pub struct HealthRun<'a> {
    pub status: RunStatus,
    pub role: &'a str,
    pub error: Option<&'a str>,
    pub updated_at: DateTime<Utc>,
}

fn minutes(from: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    (now - from).num_milliseconds().div_euclid(MINUTE_MS).max(0)
}

fn failure(verb: &str, run: &HealthRun) -> RunHealth {
    let why = run
        .error
        .filter(|error| !error.is_empty())
        .map_or_else(|| ".".to_owned(), |error| format!(": {error}"));
    RunHealth {
        word: HealthWord::Failed,
        sentence: format!("The run {verb}{why}"),
        action: Some(HealthAction::Ticket),
    }
}

fn queued(run: &HealthRun, session: bool) -> RunHealth {
    if session {
        RunHealth {
            word: HealthWord::Working,
            sentence: format!(
                "Queued. A {} session is connected and takes it next.",
                run.role
            ),
            action: None,
        }
    } else {
        RunHealth {
            word: HealthWord::WaitingForSession,
            sentence: format!(
                "No {} session is connected. This run starts when one claims it.",
                run.role
            ),
            action: Some(HealthAction::Connect),
        }
    }
}

fn claimed(run: &HealthRun, now: DateTime<Utc>) -> RunHealth {
    let silent = (now - run.updated_at).num_milliseconds();
    let minutes = minutes(run.updated_at, now);
    if silent >= AGENT_SILENCE_MS {
        RunHealth {
            word: HealthWord::Stuck,
            sentence: format!("No sign of life for {minutes} min. The agent may have stopped."),
            action: None,
        }
    } else {
        RunHealth {
            word: HealthWord::Working,
            sentence: format!("Working. Last sign of life {minutes} min ago."),
            action: None,
        }
    }
}

/// `session` tells whether a session of the run's role is connected; it only matters while queued.
pub fn run_health(run: &HealthRun, session: bool, now: DateTime<Utc>) -> RunHealth {
    match run.status {
        RunStatus::Queued => queued(run, session),
        RunStatus::Claimed => claimed(run, now),
        RunStatus::Submitted => RunHealth {
            word: HealthWord::Finished,
            sentence: "The run finished and handed its result on.".to_owned(),
            action: None,
        },
        RunStatus::Failed => failure("failed", run),
        RunStatus::Expired => failure("expired", run),
        RunStatus::Released => failure("was released before it finished", run),
    }
}
