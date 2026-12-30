#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps
)]

use bauherr_core::events::{AppEvent, Closed, parse_event};
use bauherr_core::fold::fold;
use bauherr_core::intake::ItemState;
use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge, empty_record};
use bauherr_core::state::FoldOptions;
use bauherr_server::mirror::react::{ReactCheck, ReactComment, ReactInput, ReactItem};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

pub fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

pub fn sample(kind: &str) -> Value {
    match kind {
        "intake.asked" => json!({ "round": 1 }),
        "intake.closed" => json!({ "reason": "duplicate" }),
        "run.started" => json!({ "stage": "build", "runId": "r1", "fingerprint": "fp" }),
        "brief.submitted" => json!({ "runId": "r1" }),
        "brief.approved" => json!({ "by": "rule" }),
        "build.submitted" => json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "pr": 12 }),
        "pull.adopted" => json!({ "pr": 12, "headSha": "h1", "patchId": "adopted:h1" }),
        "pull.conflicted" => json!({ "patchId": "p1", "base": "main" }),
        "checks.finished" => json!({ "patchId": "p1", "passed": true }),
        "review.submitted" => {
            json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "findings": 0 })
        }
        "verify.passed" => json!({ "runId": "r2", "patchId": "p1", "headSha": "h1" }),
        "ship.merged" => json!({ "sha": "abc123" }),
        "result.sent-back" => json!({ "note": "again" }),
        "ticket.closed" => json!({ "reason": "discarded" }),
        _ => json!({}),
    }
}

/// The event with sample data, `over` on top.
pub fn ev(kind: &str, over: Value) -> AppEvent {
    let mut data = sample(kind);
    for (key, value) in over.as_object().unwrap() {
        data[key] = value.clone();
    }
    parse_event(kind, Some(&data)).unwrap()
}

pub fn e(kind: &str) -> AppEvent {
    ev(kind, json!({}))
}

pub fn start(stage: &str, run: &str) -> AppEvent {
    ev("run.started", json!({ "stage": stage, "runId": run }))
}

pub fn then(mut events: Vec<AppEvent>, more: impl IntoIterator<Item = AppEvent>) -> Vec<AppEvent> {
    events.extend(more);
    events
}

pub fn in_brief() -> Vec<AppEvent> {
    vec![e("intake.accepted")]
}

pub fn in_build() -> Vec<AppEvent> {
    let written = [start("brief", "r1"), e("brief.submitted")];
    then(
        then(in_brief(), written),
        [ev("brief.approved", json!({ "by": "owner" }))],
    )
}

pub fn in_verify() -> Vec<AppEvent> {
    then(in_build(), [start("build", "r1"), e("build.submitted")])
}

pub fn in_ship() -> Vec<AppEvent> {
    let verified = [
        e("review.submitted"),
        e("checks.finished"),
        start("verify", "r2"),
        e("verify.passed"),
    ];
    then(in_verify(), verified)
}

pub fn adopted() -> Vec<AppEvent> {
    vec![
        e("pull.adopted"),
        e("intake.accepted"),
        e("brief.approved"),
        ev("checks.finished", json!({ "patchId": "adopted:h1" })),
    ]
}

pub fn closed_as(reason: &str) -> Vec<AppEvent> {
    then(
        in_build(),
        [ev("ticket.closed", json!({ "reason": reason }))],
    )
}

pub fn item(state: ItemState) -> ReactItem {
    ReactItem {
        state,
        head_sha: None,
        merge_sha: None,
        base_ref: None,
        conflicts: false,
    }
}

pub fn pull(state: ItemState, head: &str) -> ReactItem {
    ReactItem {
        head_sha: Some(head.to_owned()),
        merge_sha: (state == ItemState::Merged).then(|| "m1".to_owned()),
        ..item(state)
    }
}

pub fn open_pull() -> Option<ReactItem> {
    Some(pull(ItemState::Open, "h1"))
}

pub fn merged_pull() -> Option<ReactItem> {
    Some(pull(ItemState::Merged, "h1"))
}

pub fn conflicting(head: &str) -> Option<ReactItem> {
    Some(ReactItem {
        base_ref: Some("main".to_owned()),
        conflicts: true,
        ..pull(ItemState::Open, head)
    })
}

pub fn input(events: &[AppEvent]) -> ReactInput {
    let source = RecordSource {
        forge: SourceForge::Github,
        repo: "acme/app".to_owned(),
        number: 7,
        reporter: "jo".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    };
    ReactInput {
        record: empty_record(source, RecordType::Bug),
        state: fold(events, FoldOptions::default()),
        posted_at: None,
        issue: item(ItemState::Open),
        pull: None,
        comments: Vec::new(),
        checks: Vec::new(),
        required_names: Vec::new(),
        deploy: None,
        close_written: false,
    }
}

pub fn closed_issue(events: &[AppEvent]) -> ReactInput {
    ReactInput {
        issue: item(ItemState::Closed),
        ..input(events)
    }
}

pub fn with_pull(events: &[AppEvent], pull: Option<ReactItem>) -> ReactInput {
    ReactInput {
        pull,
        ..input(events)
    }
}

pub fn reply(author: &str, body: &str, created_at: &str) -> ReactComment {
    ReactComment {
        author: author.to_owned(),
        body: body.to_owned(),
        created_at: at(created_at),
    }
}

pub fn asking(events: &[AppEvent], comment: ReactComment) -> ReactInput {
    ReactInput {
        posted_at: Some(at("2026-11-10T10:00:00Z")),
        comments: vec![comment],
        ..input(events)
    }
}

pub fn closed_on_forge() -> Vec<AppEvent> {
    vec![AppEvent::TicketClosed {
        reason: Closed::ClosedOnForge,
        note: None,
    }]
}

pub const AFTER: &str = "2026-11-11T10:00:00Z";
pub fn check(name: &str, conclusion: Option<&str>) -> ReactCheck {
    ReactCheck {
        name: name.to_owned(),
        status: if conclusion.is_some() {
            "completed"
        } else {
            "in_progress"
        }
        .to_owned(),
        conclusion: conclusion.map(str::to_owned),
    }
}
