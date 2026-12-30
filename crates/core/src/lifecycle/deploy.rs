//! Waiting for the deployment after a merge.

use chrono::{DateTime, Utc};

use crate::events::AppEvent;
use crate::limits::js_trim;

pub const MINUTE_MS: i64 = 60_000;
pub const STAGING_DEPLOYMENT: &str = "Staging deployment";
pub const STAGING_VERSION: &str = "Staging version";

/// The names of a comma list: trimmed, without blanks, each once, in order.
pub fn names_of(list: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in list.unwrap_or_default().split(',').map(js_trim) {
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// Whether the wait for the deployment counts from this event; the latest such event starts it.
pub fn starts_deploy_wait(event: &AppEvent) -> bool {
    match event {
        AppEvent::ShipMerged { .. } | AppEvent::ResultAccepted { .. } => true,
        AppEvent::QuestionAnswered { option } => option == "check-again",
        _ => false,
    }
}

fn cut_at_number(url: &str, marker: &str, tail: &str) -> String {
    let numbered = |at: &usize| {
        url[at + marker.len()..].starts_with(|c: char| c.is_ascii_digit())
            && !url[*at..].contains(['\n', '\r', '\u{2028}', '\u{2029}'])
    };
    match url.match_indices(marker).map(|(at, _)| at).find(numbered) {
        Some(at) => format!("{}{tail}", &url[..at]),
        None => url.to_owned(),
    }
}

/// The page of a commit's checks, built from the URL of its pull request.
pub fn commit_checks_url(forge: &str, pull_url: &str, sha: &str) -> String {
    if forge == "gitlab" {
        cut_at_number(
            pull_url,
            "/merge_requests/",
            &format!("/commit/{sha}/pipelines"),
        )
    } else {
        cut_at_number(pull_url, "/pull/", &format!("/commit/{sha}/checks"))
    }
}

pub fn deploy_overdue(since: DateTime<Utc>, now: DateTime<Utc>, limit_minutes: i64) -> bool {
    (now - since).num_milliseconds() >= limit_minutes * MINUTE_MS
}
