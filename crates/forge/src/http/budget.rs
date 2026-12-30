use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use reqwest::header::HeaderMap;

use crate::types::Budget;

#[derive(Default)]
pub(super) struct Budgets(Mutex<HashMap<String, Budget>>);

/// `x-ratelimit-{name}` first, then `ratelimit-{name}` (GitLab).
pub(super) fn limit_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    [format!("x-ratelimit-{name}"), format!("ratelimit-{name}")]
        .iter()
        .find_map(|h| headers.get(h))
        .and_then(|v| v.to_str().ok())
}

impl Budgets {
    pub(super) fn get(&self, key: &str) -> Option<Budget> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// Records the answer's limit headers; search and GraphQL resources are not the core budget.
    pub(super) fn note(&self, key: &str, headers: &HeaderMap, now: DateTime<Utc>) {
        let (Some(remaining), Some(limit)) = (
            limit_header(headers, "remaining"),
            limit_header(headers, "limit"),
        ) else {
            return;
        };
        let resource = headers
            .get("x-ratelimit-resource")
            .and_then(|v| v.to_str().ok());
        if resource.is_some_and(|r| r != "core") {
            return;
        }
        let (Ok(remaining), Ok(limit)) = (remaining.trim().parse(), limit.trim().parse()) else {
            return;
        };
        let reset_at = limit_header(headers, "reset")
            .and_then(|r| r.trim().parse::<i64>().ok())
            .and_then(|s| DateTime::from_timestamp(s, 0));
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                key.to_owned(),
                Budget {
                    limit,
                    remaining,
                    reset_at,
                    observed_at: now,
                },
            );
    }
}
