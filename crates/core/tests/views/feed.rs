use bauherr_core::events::{CommentRole, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::runs::schema::RunStatus;
use bauherr_core::runs::steps::{StepKind, StoredStep};
use bauherr_core::views::activity::{EventView, activity_of};
use bauherr_core::views::run_feed::{
    CommentRef, FeedItem, FeedRunInput, feed_of_stage, run_feed, steering_of,
};
use serde_json::json;

use crate::support::{ev, logged};

fn run(id: i64, over: impl FnOnce(&mut FeedRunInput)) -> FeedRunInput {
    let mut run = FeedRunInput {
        id,
        stage: Stage::Build,
        role: Role::Builder,
        status: RunStatus::Submitted,
        started_at: Some("2026-12-03T10:00:00.000Z".to_owned()),
        finished_at: Some("2026-12-03T10:30:00.000Z".to_owned()),
        beat_at: "2026-12-03T10:30:00.000Z".to_owned(),
        error: None,
        steps: Vec::new(),
    };
    over(&mut run);
    run
}

fn step(at: &str, text: &str, kind: Option<StepKind>) -> StoredStep {
    serde_json::from_value(json!({ "at": at, "text": text, "kind": kind })).unwrap()
}

fn views(events: &[(&str, serde_json::Value)]) -> Vec<EventView> {
    let logged: Vec<_> = events
        .iter()
        .zip(1..)
        .map(|((kind, data), id)| logged(id, ev(kind, data.clone())))
        .collect();
    activity_of(&logged)
}

#[test]
fn runs_are_numbered_per_stage_and_role_and_steers_sit_inside_their_run() {
    let second = run(2, |run| {
        run.status = RunStatus::Claimed;
        run.started_at = Some("2026-12-03T11:00:00.000Z".to_owned());
        run.finished_at = None;
        run.steps = vec![
            serde_json::from_value(json!({ "at": "2026-12-03T11:01:00.000Z", "text": "a", "kind": "read", "files": ["x.ts"] })).unwrap(),
            serde_json::from_value(json!({ "at": "2026-12-03T11:02:00.000Z", "text": "b", "kind": "command", "status": "done" })).unwrap(),
            serde_json::from_value(json!({ "at": "2026-12-03T11:03:00.000Z", "text": "c", "kind": "test" })).unwrap(),
        ];
    });
    let first = run(1, |run| {
        run.steps = vec![step("2026-12-03T10:01:00.000Z", "legacy", None)];
    });
    let comments = [CommentRef {
        id: 5,
        at: "2026-12-03T11:02:30.000Z".to_owned(),
        author: "sam".to_owned(),
        role: CommentRole::Bauherr,
        text: "steer".to_owned(),
    }];
    let steering = steering_of(&comments, &[]);
    let feed = run_feed(&[first, second], &[], &steering);
    let in_build = feed_of_stage(&feed, Stage::Build);
    let [FeedItem::Run(first), FeedItem::Run(second)] = in_build.as_slice() else {
        panic!("two runs");
    };
    assert_eq!(first.round, 1);
    assert_eq!(
        (
            first.steps[0].kind,
            first.steps[0].text.as_str(),
            first.steps[0].status.as_str()
        ),
        (StepKind::Note, "legacy", "done")
    );
    assert_eq!(second.round, 2);
    let kinds: Vec<String> = second
        .steps
        .iter()
        .map(|step| format!("{}:{}", step.kind, step.status))
        .collect();
    assert_eq!(
        kinds,
        ["read:done", "command:done", "steer:done", "test:running"]
    );
}

#[test]
fn an_event_sits_in_the_stage_it_happened_in_and_noise_is_left_out() {
    let events = views(&[
        ("brief.approved", json!({ "by": "owner" })),
        ("request.commented", json!({})),
    ]);
    let feed = run_feed(&[], &events, &[]);
    assert_eq!(feed.len(), 1);
    let FeedItem::Event(event) = &feed[0] else {
        panic!("an event");
    };
    assert_eq!(
        (event.stage, event.text.as_str()),
        (Stage::Intake, "The owner approved the Brief")
    );
}

#[test]
fn a_steer_is_read_when_the_first_delivery_reaches_it() {
    let comments = [CommentRef {
        id: 2,
        at: "2026-12-03T11:02:30.000Z".to_owned(),
        author: "sam".to_owned(),
        role: CommentRole::ProductOwner,
        text: "steer".to_owned(),
    }];
    let events = [
        logged(1, ev("run.comments.delivered", json!({ "through": 1 }))),
        logged(
            2,
            ev(
                "run.comments.delivered",
                json!({ "through": 2, "count": 1 }),
            ),
        ),
    ];
    let steering = steering_of(&comments, &events);
    assert_eq!(
        steering[0].read_at.as_deref(),
        Some("2026-11-01T00:02:00.000Z")
    );
    assert_eq!(steering_of(&comments, &[])[0].read_at, None);
}

#[test]
fn the_feed_serializes_with_a_type_tag() {
    let feed = run_feed(&[run(1, |_| {})], &[], &[]);
    let value = serde_json::to_value(&feed).unwrap();
    assert_eq!(value[0]["type"], "run");
    assert_eq!(value[0]["startedAt"], "2026-12-03T10:00:00.000Z");
}
