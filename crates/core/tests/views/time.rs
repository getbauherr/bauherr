use bauherr_core::events::{AppEvent, Stage};
use bauherr_core::views::insights::{median, summarize};
use bauherr_core::views::model_cost::{
    ModelDay, ModelTotals, day_keys, model_cost_view, outside_since,
};
use bauherr_core::views::time_split::{Split, Stay, TicketTime, TimedEvent, TimedRun, time_of};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::support::{at, ev};

fn timed(minutes: i64, kind: &str, over: Value) -> TimedEvent {
    TimedEvent {
        event: ev(kind, over),
        at: at(minutes),
    }
}

fn run(created: i64, started: Option<i64>, finished: Option<i64>) -> TimedRun {
    TimedRun {
        created_at: at(created),
        started_at: started.map(at),
        finished_at: finished.map(at),
    }
}

fn now() -> DateTime<Utc> {
    at(10_000)
}

fn by_rule() -> Vec<TimedEvent> {
    vec![
        timed(0, "intake.accepted", json!({})),
        timed(10, "brief.submitted", json!({ "runId": "1" })),
        timed(12, "brief.approved", json!({ "by": "rule" })),
    ]
}

fn happy() -> TicketTime {
    time_of(
        at(0),
        &[
            timed(6, "intake.accepted", json!({})),
            timed(20, "brief.submitted", json!({ "runId": "2" })),
            timed(50, "brief.approved", json!({ "by": "owner" })),
            timed(115, "build.submitted", json!({ "runId": "3" })),
            timed(126, "review.submitted", json!({ "runId": "4" })),
            timed(136, "checks.finished", json!({ "passed": true })),
            timed(147, "verify.passed", json!({ "runId": "5" })),
            timed(148, "ship.merged", json!({ "sha": "m1" })),
            timed(200, "result.accepted", json!({})),
        ],
        &[
            run(0, Some(2), Some(6)),
            run(6, Some(8), Some(20)),
            run(50, Some(55), Some(115)),
            run(115, Some(116), Some(126)),
            run(136, Some(137), Some(147)),
        ],
        now(),
    )
}

fn minutes(time: &TicketTime, stage: Stage) -> [f64; 5] {
    let stay = time.stays.iter().find(|stay| stay.stage == stage).unwrap();
    let s = stay.split;
    [stay.seconds, s.agent, s.you, s.ci, s.queued].map(|seconds| seconds / 60.0)
}

#[test]
fn issue_to_done_runs_from_the_record_to_the_accepted_result() {
    let time = happy();
    assert_eq!(time.done_at.as_deref(), Some("2026-11-01T03:20:00.000Z"));
    assert!((time.seconds - 200.0 * 60.0).abs() < f64::EPSILON);
}

#[test]
fn each_stage_splits_into_agent_you_ci_and_queued() {
    let time = happy();
    assert_eq!(minutes(&time, Stage::Intake), [6.0, 4.0, 0.0, 0.0, 2.0]);
    assert_eq!(minutes(&time, Stage::Brief), [44.0, 12.0, 30.0, 0.0, 2.0]);
    assert_eq!(minutes(&time, Stage::Build), [65.0, 60.0, 0.0, 0.0, 5.0]);
    assert_eq!(minutes(&time, Stage::Verify), [32.0, 20.0, 0.0, 10.0, 2.0]);
    assert_eq!(minutes(&time, Stage::Ship), [53.0, 0.0, 52.0, 0.0, 0.0]);
    assert!((time.you / 60.0 - 82.0).abs() < 1e-9);
}

#[test]
fn a_brief_the_rule_approves_counts_the_whole_stay_but_no_wait_part() {
    let time = time_of(at(0), &by_rule(), &[run(0, Some(1), Some(10))], now());
    let brief = time
        .stays
        .iter()
        .find(|stay| stay.stage == Stage::Brief)
        .unwrap();
    assert!((brief.seconds - 12.0 * 60.0).abs() < f64::EPSILON);
    assert_eq!(
        brief.split,
        Split {
            agent: 9.0 * 60.0,
            you: 0.0,
            ci: 0.0,
            queued: 60.0
        }
    );
}

#[test]
fn an_unclassified_wait_stays_out_of_the_four_parts() {
    let time = time_of(at(0), &by_rule(), &[], now());
    assert_eq!(time.stays[0].split, Split::default());
}

#[test]
fn a_stage_entered_twice_is_two_stays() {
    let patch = |id: &str, run: &str| json!({ "runId": run, "patchId": id, "headSha": "def" });
    let time = time_of(
        at(0),
        &[
            timed(0, "intake.accepted", json!({})),
            timed(0, "brief.approved", json!({ "by": "rule" })),
            timed(10, "build.submitted", json!({ "runId": "1" })),
            timed(
                20,
                "verify.changes",
                json!({ "runId": "2", "patchId": "p1" }),
            ),
            timed(30, "build.submitted", patch("p2", "3")),
            timed(40, "verify.passed", patch("p2", "4")),
            timed(41, "ship.merged", json!({ "sha": "m" })),
            timed(50, "result.accepted", json!({})),
            timed(60, "result.sent-back", json!({ "note": "again" })),
            timed(70, "brief.changes-requested", json!({ "note": "n" })),
        ],
        &[],
        now(),
    );
    let stages: Vec<&str> = time.stays.iter().map(|stay| stay.stage.as_str()).collect();
    assert_eq!(
        stages,
        [
            "build", "verify", "build", "verify", "ship", "build", "brief"
        ]
    );
    assert_eq!(
        (time.verify_rounds, time.sent_back, time.briefs_changed),
        (1, 1, 1)
    );
    assert_eq!(time.done_at, None);
}

#[test]
fn an_archived_ticket_ends_closed_not_done() {
    let time = time_of(
        at(0),
        &[
            timed(0, "intake.accepted", json!({})),
            timed(15, "ticket.closed", json!({ "reason": "archived" })),
        ],
        &[],
        now(),
    );
    assert!(time.closed);
    assert_eq!(time.done_at, None);
    assert!((time.seconds - 15.0 * 60.0).abs() < f64::EPSILON);
}

#[test]
fn an_open_ticket_runs_to_now_and_a_live_queued_run_counts_as_queued() {
    let time = time_of(
        at(0),
        &[timed(0, "intake.accepted", json!({}))],
        &[run(10, None, None), run(0, Some(1), Some(10))],
        at(30),
    );
    assert!((time.seconds - 30.0 * 60.0).abs() < f64::EPSILON);
    let split = time.stays[0].split;
    assert!((split.agent - 9.0 * 60.0).abs() < f64::EPSILON);
    assert!((split.queued - (60.0 + 20.0 * 60.0)).abs() < f64::EPSILON);
}

#[test]
fn a_wait_for_deploy_checks_is_ci_until_deployed() {
    let merged = |extra: Option<TimedEvent>| {
        let mut events = vec![
            timed(0, "intake.accepted", json!({})),
            timed(1, "brief.approved", json!({ "by": "rule" })),
            timed(2, "build.submitted", json!({})),
            timed(3, "verify.passed", json!({})),
            timed(4, "ship.merged", json!({ "sha": "m" })),
            timed(10, "ship.deploy-stalled", json!({})),
        ];
        events.extend(extra);
        time_of(at(0), &events, &[], at(20))
    };
    let ship = |time: &TicketTime| {
        time.stays
            .iter()
            .rfind(|stay| stay.stage == Stage::Ship)
            .unwrap()
            .clone()
    };
    let stalled = ship(&merged(None)).split;
    assert!((stalled.ci - 16.0 * 60.0).abs() < f64::EPSILON && stalled.you == 0.0);
    let deployed = ship(&merged(Some(timed(15, "ship.deployed", json!({}))))).split;
    assert!((deployed.ci - 11.0 * 60.0).abs() < f64::EPSILON);
}

fn ticket(minutes: f64, brief: (f64, f64), rounds: usize, sent_back: usize) -> TicketTime {
    TicketTime {
        created_at: "2026-11-01T00:00:00.000Z".to_owned(),
        done_at: Some("2026-11-01T01:00:00.000Z".to_owned()),
        closed: false,
        seconds: minutes * 60.0,
        stays: vec![Stay {
            stage: Stage::Brief,
            seconds: brief.0 * 60.0,
            split: Split {
                agent: 0.0,
                you: brief.1 * 60.0,
                ci: 0.0,
                queued: 0.0,
            },
        }],
        you: brief.1 * 60.0,
        verify_rounds: rounds,
        sent_back,
        briefs_changed: 0,
    }
}

#[test]
fn medians_of_an_odd_and_an_even_count_and_shares_of_rounds_and_send_backs() {
    let odd = summarize(&[
        ticket(60.0, (10.0, 5.0), 2, 0),
        ticket(30.0, (20.0, 10.0), 0, 0),
        ticket(120.0, (30.0, 30.0), 0, 1),
    ]);
    assert_eq!(odd.done, 3);
    assert_eq!(odd.median_seconds, Some(3600.0));
    assert!((odd.verify_rounds_per_ticket.unwrap() - 2.0 / 3.0).abs() < 1e-12);
    assert!((odd.sent_back_share.unwrap() - 1.0 / 3.0).abs() < 1e-12);
    assert!((odd.more_than_one_round_share.unwrap() - 1.0 / 3.0).abs() < 1e-12);
    let even = summarize(&[
        ticket(30.0, (10.0, 0.0), 0, 0),
        ticket(60.0, (30.0, 0.0), 0, 0),
    ]);
    assert_eq!(even.median_seconds, Some(2700.0));
    assert_eq!(even.stages[0].seconds, 1200.0);
}

#[test]
fn a_stage_split_scales_to_its_median_and_the_largest_wait_is_named() {
    let summary = summarize(&[
        ticket(60.0, (10.0, 5.0), 0, 0),
        ticket(30.0, (20.0, 10.0), 0, 0),
        ticket(120.0, (30.0, 30.0), 0, 0),
    ]);
    let brief = &summary.stages[0];
    assert_eq!(brief.seconds, 1200.0);
    assert!((brief.split.you - 1200.0 * 45.0 / 60.0).abs() < 1e-9);
    assert_eq!(
        summary.sentence.as_deref(),
        Some("Waiting on you is the largest share in Brief.")
    );
}

#[test]
fn no_tickets_have_no_medians_and_no_sentence() {
    let empty = summarize(&[]);
    assert_eq!(
        (
            empty.done,
            empty.median_seconds,
            empty.sent_back_share,
            empty.sentence,
            empty.stages.len()
        ),
        (0, None, None, None, 0)
    );
    assert_eq!(median(&[]), None);
}

#[test]
fn an_all_zero_split_has_no_largest_wait() {
    let mut zero = ticket(10.0, (5.0, 0.0), 0, 0);
    zero.stays[0].split = Split::default();
    assert_eq!(summarize(&[zero]).largest_wait, None);
}

fn totals(model: &str, connection: Option<&str>, cost: Option<f64>, requests: f64) -> ModelTotals {
    ModelTotals {
        model: model.to_owned(),
        connection: connection.map(str::to_owned),
        connection_name: connection.map(|name| format!("{name} name")),
        provider: connection.map(|_| "openrouter".to_owned()),
        runs: 2,
        requests,
        failed: 1.0,
        cost,
        unpriced: cost.is_none(),
        unpriced_requests: if cost.is_none() { requests } else { 0.0 },
        accepted_tickets: 2,
        accepted_all: 4,
    }
}

#[test]
fn model_costs_have_shares_daily_series_and_unpriced_models_have_no_share() {
    let now = at(0);
    let view = model_cost_view(
        &[
            totals("small", None, Some(1.0), 10.0),
            totals("big", Some("openrouter"), Some(3.0), 30.0),
            totals("free", None, None, 5.0),
        ],
        &[ModelDay {
            model: "big".to_owned(),
            connection: Some("openrouter".to_owned()),
            day: "2026-11-01".to_owned(),
            cost: Some(3.0),
        }],
        2,
        now,
    );
    let keys: Vec<&str> = view.rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["openrouter/big", "/small", "/free"]);
    assert_eq!(view.rows[0].series, [0.0, 0.0, 3.0]);
    assert_eq!(view.rows[0].share, Some(0.75));
    assert_eq!(view.rows[0].provider, "openrouter");
    assert_eq!(view.rows[0].connection.as_deref(), Some("openrouter name"));
    assert_eq!(view.rows[1].provider, "subscription");
    assert_eq!(view.rows[2].share, None);
    assert!(view.rows[2].unpriced);
    assert_eq!(
        (
            view.total,
            view.accepted,
            view.per_accepted,
            view.requests,
            view.unpriced_requests,
            view.has_unpriced
        ),
        (4.0, 4, Some(1.0), 45, 5, true)
    );
    assert_eq!(view.failed_share, Some(3.0 / 45.0));
    let top = view.top.unwrap();
    assert_eq!(
        (top.model.as_str(), top.cost, top.share),
        ("big", 3.0, 0.75)
    );
}

#[test]
fn an_empty_range_is_an_empty_view() {
    let view = model_cost_view(&[], &[], 7, at(0));
    assert_eq!(
        (
            view.rows.len(),
            view.total,
            view.accepted,
            view.per_accepted,
            view.failed_share,
            view.top.is_none()
        ),
        (0, 0.0, 0, None, None, true)
    );
    assert_eq!(day_keys(at(0), 7).len(), 8);
    assert_eq!(
        day_keys(at(0), 2),
        ["2026-10-30", "2026-10-31", "2026-11-01"]
    );
}

#[test]
fn outside_cost_counts_only_days_in_range_and_never_invents_zero() {
    let days: BTreeMap<String, f64> = [
        ("2026-10-01".to_owned(), 5.0),
        ("2026-10-30".to_owned(), 1.0),
        ("2026-11-01".to_owned(), 2.0),
    ]
    .into();
    assert_eq!(outside_since(Some(&days), "2026-10-30"), Some(3.0));
    assert_eq!(outside_since(None, "2026-10-30"), None);
}

#[test]
fn an_event_enum_is_not_needed_for_time() {
    let event: AppEvent = ev("ship.deployed", json!({}));
    assert_eq!(event.kind().as_str(), "ship.deployed");
}
