use bauherr_core::events::{Actor, AppEvent, EventType, parse_event};
use bauherr_core::views::activity::LoggedEvent;
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Map, Value, json};

pub const BASE: &str = "2026-11-01T00:00:00Z";

pub fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(BASE).unwrap().to_utc() + TimeDelta::minutes(minutes)
}

/// One valid data object per event type, as the TypeScript fixtures have it.
pub fn sample(kind: &str) -> Value {
    match kind {
        "intake.asked" => json!({ "round": 1 }),
        "intake.closed" => json!({ "reason": "duplicate" }),
        "run.started" => json!({ "stage": "build", "runId": "r1", "fingerprint": "fp" }),
        "run.failed" => json!({ "stage": "build", "runId": "r1", "reason": "no result" }),
        "run.released" => json!({ "stage": "build", "runId": "r1" }),
        "run.expired" => {
            json!({ "stage": "build", "runId": "r1", "reason": "no heartbeat for 30 minutes" })
        }
        "brief.submitted" => json!({ "runId": "r1" }),
        "brief.approved" => json!({ "by": "rule" }),
        "brief.changes-requested" => json!({ "note": "shorter" }),
        "brief.refined" => json!({
            "from": { "kind": "answer", "text": "Disk", "decisionId": "d1", "ref": "c1" },
            "reply": "Changed C1.", "status": "ask", "topics": ["scope"], "refs": ["c1"],
            "marks": [{ "part": "criteria", "ref": "c1", "kind": "changed", "old": "before" }],
            "changes": ["Changed: C1"],
        }),
        "brief.refine-failed" => json!({
            "from": { "kind": "answer", "text": "Disk", "decisionId": "d1" }, "reason": "model down",
        }),
        "build.submitted" => json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "pr": 12 }),
        "build.already-done" => {
            json!({ "runId": "r1", "by": "#9", "evidence": "src/list.ts already returns the rows" })
        }
        "pull.adopted" => json!({ "pr": 12, "headSha": "h1", "patchId": "adopted:h1" }),
        "pull.conflicted" => json!({ "patchId": "p1", "base": "main" }),
        "pull.updated" => json!({ "patchId": "p1", "headSha": "h2" }),
        "checks.finished" => json!({ "patchId": "p1", "passed": true }),
        "review.submitted" => {
            json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "findings": 0 })
        }
        "verify.passed" => json!({ "runId": "r2", "patchId": "p1", "headSha": "h1" }),
        "verify.changes" => json!({ "runId": "r2", "patchId": "p1" }),
        "ship.merged" => json!({ "sha": "abc123" }),
        "ship.deploy-stalled" => json!({ "reason": "failed", "checks": ["deploy"] }),
        "result.sent-back" => json!({ "note": "not yet" }),
        "owner.note" => json!({ "note": "try the other way" }),
        "request.commented" => json!({
            "messageId": 1, "author": "maria", "role": "product-owner",
            "text": "Does it export PDF", "files": 0,
        }),
        "run.comments.delivered" => json!({ "runId": "1", "through": 1, "count": 1 }),
        "ticket.closed" => json!({ "reason": "discarded" }),
        "ticket.blocked" => json!({ "reason": "Waiting for #1" }),
        "criteria.dropped" => json!({ "criteria": ["c1"], "note": "not needed" }),
        "verify.overridden" => json!({ "patchId": "p1", "headSha": "h1" }),
        "question.asked" => json!({ "reason": "failed-runs", "options": ["retry", "discard"] }),
        "question.answered" => json!({ "option": "retry" }),
        "forge.write.started" | "forge.write.done" => {
            json!({ "kind": "close", "target": { "repo": "acme/app", "number": 7 } })
        }
        "forge.write.failed" => json!({
            "kind": "merge", "target": { "repo": "acme/app", "number": 7 }, "reason": "head moved",
        }),
        "forge.write.deferred" => json!({
            "kind": "question", "target": { "repo": "acme/app", "number": 7 }, "body": "Which browser?",
        }),
        _ => json!({}),
    }
}

/// An event of `kind` with the sample data and the given fields over it.
pub fn ev(kind: &str, over: Value) -> AppEvent {
    let mut data: Map<String, Value> = sample(kind).as_object().cloned().unwrap();
    data.extend(over.as_object().cloned().unwrap_or_default());
    parse_event(kind, Some(&Value::Object(data))).unwrap_or_else(|error| panic!("{kind}: {error}"))
}

pub fn plain(kind: &str) -> AppEvent {
    ev(kind, json!({}))
}

pub fn logged(id: i64, event: AppEvent) -> LoggedEvent {
    LoggedEvent {
        id,
        event,
        actor: Actor::Owner,
        created_at: at(id),
    }
}

pub fn every_event() -> Vec<AppEvent> {
    EventType::WORDS
        .iter()
        .map(|(word, _)| plain(word))
        .collect()
}
