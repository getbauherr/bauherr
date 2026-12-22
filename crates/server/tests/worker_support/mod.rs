#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::sync::{Arc, Mutex};

use bauherr_server::jobs::{Handlers, NewJob, SCHEDULES};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing::subscriber::DefaultGuard;

pub const MINUTELY: [&str; 7] = [
    "reclaim-jobs",
    "resync-knowledge",
    "watch-gateway",
    "expire-runs",
    "sync-mirror",
    "intake-sweep",
    "advance-releases",
];

pub fn every_schedule() -> Vec<&'static str> {
    SCHEDULES.iter().map(|schedule| schedule.name).collect()
}

/// What the handlers were called for, in order: the name, or the payload of a job.
#[derive(Clone, Default)]
pub struct Calls(Arc<Mutex<Vec<Value>>>);

impl Calls {
    pub fn note(&self, call: Value) {
        self.0.lock().unwrap().push(call);
    }

    pub fn seen(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }

    /// The calls in the order of their text: handlers that run at once note in any order.
    pub fn sorted(&self) -> Vec<Value> {
        let mut seen = self.seen();
        seen.sort_by_key(Value::to_string);
        seen
    }

    /// Handlers for `names` that succeed and note their call.
    pub fn handlers(&self, names: &[&'static str]) -> Handlers {
        names
            .iter()
            .copied()
            .fold(Handlers::default(), |handlers, name| {
                let calls = self.clone();
                handlers.register(name, move |_, payload: Value| {
                    let calls = calls.clone();
                    async move {
                        let noted = if payload.is_null() {
                            json!(name)
                        } else {
                            payload
                        };
                        calls.note(noted);
                        Ok(())
                    }
                })
            })
    }
}

pub async fn errors(pool: &PgPool) -> Vec<(String, Option<String>)> {
    sqlx::query_as("SELECT name, last_error FROM schedules ORDER BY name")
        .fetch_all(pool)
        .await
        .unwrap()
}

pub fn job(kind: &str, payload: Value, run_at: DateTime<Utc>) -> NewJob<'_> {
    NewJob {
        kind,
        payload,
        supersede_key: None,
        run_at,
    }
}

/// The log lines written on this thread while the guard of `capture` lives.
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    pub fn capture() -> (Self, DefaultGuard) {
        let logs = Self::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer({
                let logs = logs.clone();
                move || logs.clone()
            })
            .finish();
        (logs, tracing::subscriber::set_default(subscriber))
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
