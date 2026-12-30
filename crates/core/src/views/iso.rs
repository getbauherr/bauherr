//! Instants as the API writes them: `2026-11-19T10:00:00.000Z`.

use chrono::{DateTime, SecondsFormat, Utc};

pub fn iso(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}
