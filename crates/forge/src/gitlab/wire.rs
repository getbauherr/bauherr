use chrono::{DateTime, SecondsFormat, Timelike, Utc};
use serde_json::Value;

use crate::types::{
    Check, CloseReason, Comment, ForgeError, IssueRef, Release, Repository, Result,
};

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// `encodeURIComponent`: everything but `A-Za-z0-9-_.!~*'()` is percent-encoded.
pub(super) fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 15)]));
        }
    }
    out
}

pub(super) fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

pub(super) fn num(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

pub(super) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn truthy(v: &Value) -> bool {
    v.as_bool() == Some(true)
}

/// A string, or `None` for anything else including `null`.
pub(super) fn maybe_text(v: &Value) -> Option<&str> {
    v.as_str()
}

pub(super) fn id_text(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

pub(super) fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// A forge time cut to whole seconds; a missing or unreadable time reads as the epoch.
pub(super) fn secs(s: &str) -> DateTime<Utc> {
    parse_time(s)
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(DateTime::UNIX_EPOCH)
}

pub(super) fn iso_millis(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(super) fn missing<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(ForgeError::NotFound { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn close_reason_name(reason: CloseReason) -> &'static str {
    match reason {
        CloseReason::Completed => "completed",
        CloseReason::NotPlanned => "not_planned",
        CloseReason::Duplicate => "duplicate",
    }
}

pub(super) fn close_reason_label(reason: CloseReason) -> String {
    format!("bauherr:close-reason:{}", close_reason_name(reason))
}

pub(super) const CLOSE_REASONS: [CloseReason; 3] = [
    CloseReason::Completed,
    CloseReason::NotPlanned,
    CloseReason::Duplicate,
];

fn is_project_bot(username: &str) -> bool {
    let rest = username
        .strip_prefix("project_")
        .or_else(|| username.strip_prefix("group_"));
    rest.is_some_and(|r| {
        let digits = r.bytes().take_while(u8::is_ascii_digit).count();
        digits > 0 && r[digits..].starts_with("_bot")
    })
}

pub(super) fn is_bot(author: &Value) -> bool {
    truthy(&author["bot"]) || is_project_bot(text(&author["username"]))
}

pub(super) fn labels(v: &Value) -> Vec<String> {
    list(v).iter().map(|l| text(l).to_owned()).collect()
}

pub(super) fn usernames(v: &Value) -> Vec<String> {
    list(v)
        .iter()
        .map(|a| text(&a["username"]).to_owned())
        .collect()
}

pub(super) fn issue_ref(v: &Value) -> IssueRef {
    IssueRef {
        number: num(&v["iid"]),
        updated_at: secs(text(&v["updated_at"])),
    }
}

pub(super) fn comment(v: &Value) -> Comment {
    let updated = text(&v["updated_at"]);
    let created = text(&v["created_at"]);
    Comment {
        id: id_text(&v["id"]),
        author: text(&v["author"]["username"]).to_owned(),
        body: text(&v["body"]).to_owned(),
        created_at: secs(created),
        updated_at: secs(if updated.is_empty() { created } else { updated }),
    }
}

pub(super) fn repository(v: &Value) -> Repository {
    Repository {
        full_name: text(&v["path_with_namespace"]).to_owned(),
        default_branch: text(&v["default_branch"]).to_owned(),
        url: text(&v["web_url"]).to_owned(),
    }
}

/// A pipeline job or bridge as a check. Anything not finished reads `in_progress`.
pub(super) fn check(job: &Value) -> Check {
    let done = |conclusion: &str| Check {
        name: text(&job["name"]).to_owned(),
        status: "completed".to_owned(),
        conclusion: Some(conclusion.to_owned()),
        ..Check::default()
    };
    match text(&job["status"]) {
        "success" => done("success"),
        "failed" => done(if truthy(&job["allow_failure"]) {
            "neutral"
        } else {
            "failure"
        }),
        "canceled" => done("cancelled"),
        "skipped" | "manual" => done("skipped"),
        _ => Check {
            name: text(&job["name"]).to_owned(),
            status: "in_progress".to_owned(),
            ..Check::default()
        },
    }
}

pub(super) fn release(v: &Value) -> Release {
    let tag = text(&v["tag_name"]).to_owned();
    let created = maybe_text(&v["created_at"]).or_else(|| maybe_text(&v["released_at"]));
    Release {
        id: tag.clone(),
        tag,
        sha: text(&v["commit"]["id"]).to_owned(),
        body: text(&v["description"]).to_owned(),
        url: text(&v["_links"]["self"]).to_owned(),
        created_at: created.and_then(parse_time),
        draft: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn enc_matches_encode_uri_component() {
        assert_eq!(enc("g/p"), "g%2Fp");
        assert_eq!(enc("d x/a.md"), "d%20x%2Fa.md");
        assert_eq!(enc("bauherr/7-1"), "bauherr%2F7-1");
        assert_eq!(enc("a-b_c.d!e~f*g'h(i)"), "a-b_c.d!e~f*g'h(i)");
        assert_eq!(enc("hé:#"), "h%C3%A9%3A%23");
    }

    #[test]
    fn secs_cuts_the_fraction_and_keeps_the_instant() {
        assert_eq!(
            secs("2026-10-30T10:00:00.123Z").to_rfc3339(),
            "2026-10-30T10:00:00+00:00"
        );
        assert_eq!(
            secs("2026-10-30T10:00:00.900+02:00").to_rfc3339(),
            "2026-10-30T08:00:00+00:00"
        );
        assert_eq!(secs(""), DateTime::UNIX_EPOCH);
    }

    #[test]
    fn project_and_group_bots_are_recognised() {
        for (user, bot) in [
            ("project_5_bot_abc", true),
            ("group_12_bot", true),
            ("project_bot", false),
            ("project_5bot", false),
            ("jo", false),
        ] {
            assert_eq!(is_bot(&json!({ "username": user })), bot, "{user}");
        }
        assert!(is_bot(&json!({ "username": "jo", "bot": true })));
    }

    #[test]
    fn job_statuses_map_to_checks() {
        let table = [
            ("success", false, "completed", Some("success")),
            ("failed", false, "completed", Some("failure")),
            ("failed", true, "completed", Some("neutral")),
            ("manual", true, "completed", Some("skipped")),
            ("skipped", false, "completed", Some("skipped")),
            ("canceled", false, "completed", Some("cancelled")),
            ("running", false, "in_progress", None),
            ("created", false, "in_progress", None),
        ];
        for (status, allow, state, conclusion) in table {
            let c = check(&json!({ "name": "j", "status": status, "allow_failure": allow }));
            assert_eq!(
                (c.status.as_str(), c.conclusion.as_deref()),
                (state, conclusion),
                "{status} {allow}"
            );
        }
    }
}
