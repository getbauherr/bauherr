use bauherr_core::decisions::verify_rounds_options;
use bauherr_core::events::AppEvent;
use bauherr_core::fingerprint::{canonical_json, fingerprint};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{Step, blocked_reason, brief_gate, can_archive, can_go_back, next};
use bauherr_core::record::schema::TicketRecord;
use bauherr_core::state::{FoldOptions, State};
use serde_json::{Value, json};

use crate::support::{
    arg, blockers, briefed, config, event, fold_options, out, replay, samples, step_json,
    test_config, to_json, vectors,
};

#[test]
fn folds_every_log_of_the_typescript_tests_to_the_same_state() {
    replay("fold", |row| {
        let events: Vec<AppEvent> = arg(row, 0);
        out(fold(&events, fold_options(row["args"].get(1))))
    });
}

#[test]
fn answers_the_same_next_step() {
    replay("next", |row| {
        let (record, state): (TicketRecord, State) = (arg(row, 0), arg(row, 1));
        let step = next(
            &record,
            &state,
            &config(&row["args"][2]),
            &blockers(row["args"].get(3)),
        );
        json!({ "out": step_json(&step) })
    });
}

#[test]
fn gates_a_brief_for_the_same_reason() {
    replay("briefGate", |row| {
        let record: TicketRecord = arg(row, 0);
        let areas: Vec<String> =
            serde_json::from_value(row["args"][1]["riskAreas"].clone()).unwrap();
        out(brief_gate(&record, &areas))
    });
}

#[test]
fn knows_when_a_ticket_can_go_back_or_be_archived() {
    replay("canGoBack", |row| out(can_go_back(&arg::<State>(row, 0))));
    replay("canArchive", |row| out(can_archive(&arg::<State>(row, 0))));
}

#[test]
fn words_blockers_and_the_verify_round_options() {
    replay("blockedReason", |row| {
        out(blocked_reason(&blockers(row["args"].get(0))))
    });
    replay("verifyRoundsOptions", |row| {
        out(verify_rounds_options(arg(row, 0)))
    });
}

#[test]
fn fingerprints_like_javascript() {
    replay("fingerprint", |row| out(fingerprint(&row["args"][0])));
    let pinned = json!({ "stage": "build", "version": 3, "note": null });
    assert_eq!(
        fingerprint(&pinned),
        "e050c2ef3a46f295a419b052664fbdd8faa7fc1f068b37af9f65e15b6eb81772"
    );
    assert_eq!(
        fingerprint(&json!("x")),
        "ba2df4903a2c14e86dc3bcca58911b44ac1d2514b7227bf6eb08cfb978f55a1b"
    );
}

#[test]
fn fingerprints_floats_read_from_json_text_like_javascript() {
    let texts = [
        (
            "{\"n\":[0.9999999999999999,-14891.793562144507,1258.7524670246057,33.33333333333333,\
             66.66666666666667,14.285714285714286,0.30000000000000004,8.333333333333334]}",
            "69beb473f2ff89ef74657bb4cfd19aa1c05878e1e8a009f041ed725d2de966ed",
        ),
        (
            "{\"sendBackPercent\":14.285714285714286,\"usd\":1258.7524670246057}",
            "e45c9e0af12c2fb4b8278022caf1d4a0ef10f29483db255dcc676bf82daa8639",
        ),
    ];
    for (text, digest) in texts {
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(canonical_json(&value), text);
        assert_eq!(fingerprint(&value), digest);
    }
}

#[test]
fn walks_the_happy_path_one_event_at_a_time() {
    let start = |stage: &str, run: &str| {
        event(
            "run.started",
            json!({ "stage": stage, "runId": run, "fingerprint": "fp" }),
        )
    };
    let by_rule = event("brief.approved", json!({ "by": "rule" }));
    let submitted = json!({ "runId": "r1", "patchId": "p1", "headSha": "h1", "pr": 12 });
    let reviewed = json!({ "runId": "r2", "patchId": "p1", "headSha": "h1", "findings": 0 });
    let path: Vec<(Option<AppEvent>, Value)> = vec![
        (
            None,
            json!({ "kind": "run", "stage": "intake", "role": "builder" }),
        ),
        (
            Some(event("intake.accepted", json!({}))),
            json!({ "kind": "run", "stage": "brief", "role": "builder" }),
        ),
        (
            Some(start("brief", "r1")),
            json!({ "kind": "wait", "on": "run" }),
        ),
        (
            Some(event("brief.submitted", json!({ "runId": "r1" }))),
            json!({ "kind": "emit", "event": by_rule }),
        ),
        (
            Some(by_rule.clone()),
            json!({ "kind": "run", "stage": "build", "role": "builder" }),
        ),
        (
            Some(start("build", "r1")),
            json!({ "kind": "wait", "on": "run" }),
        ),
        (
            Some(event("build.submitted", submitted)),
            json!({ "kind": "run", "stage": "verify", "role": "reviewer" }),
        ),
        (
            Some(start("verify", "r2")),
            json!({ "kind": "wait", "on": "run" }),
        ),
        (
            Some(event("review.submitted", reviewed)),
            json!({ "kind": "wait", "on": "checks" }),
        ),
        (
            Some(event(
                "checks.finished",
                json!({ "patchId": "p1", "passed": true }),
            )),
            json!({ "kind": "run", "stage": "verify", "role": "verifier" }),
        ),
        (
            Some(start("verify", "r3")),
            json!({ "kind": "wait", "on": "run" }),
        ),
        (
            Some(event(
                "verify.passed",
                json!({ "runId": "r3", "patchId": "p1", "headSha": "h1" }),
            )),
            json!({ "kind": "effect", "effect": "merge" }),
        ),
        (
            Some(event("ship.merged", json!({ "sha": "abc123" }))),
            json!({ "kind": "card", "card": "result", "reason": "result", "options": [] }),
        ),
        (
            Some(event("result.accepted", json!({}))),
            json!({ "kind": "done" }),
        ),
    ];
    let (record, config) = (briefed(), test_config());
    let mut log: Vec<AppEvent> = Vec::new();
    for (index, (appended, step)) in path.into_iter().enumerate() {
        log.extend(appended);
        let state = fold(&log, FoldOptions::default());
        assert_eq!(
            step_json(&next(&record, &state, &config, &[])),
            step,
            "after event {index}"
        );
    }
}

/// The generator of the TypeScript test: `seed = imul(seed, 1664525) + 1013904223`, as a fraction of 2^32.
struct Seeded(u32);

impl Seeded {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(self.0) / 4_294_967_296.0 * limit as f64).floor() as usize
    }
}

#[test]
fn replays_400_random_logs_to_the_states_and_steps_typescript_reached() {
    let (pool, record) = (samples(), briefed());
    let digests: Vec<String> = serde_json::from_value(Value::Array(vectors("replay"))).unwrap();
    let mut random = Seeded(20_261_119);
    let mut digest = digests.iter();
    for round in 0..400 {
        let length = random.below(30);
        let log: Vec<AppEvent> = (0..length)
            .map(|_| pool[random.below(pool.len())].clone())
            .collect();
        for deploy_checks in [false, true] {
            let options = FoldOptions {
                deploy_checks,
                ..FoldOptions::default()
            };
            let config = bauherr_core::lifecycle::Config {
                deploy_checks,
                ..test_config()
            };
            let state = fold(&log, options);
            assert_eq!(
                fold(&log, options),
                state,
                "the fold is not deterministic in round {round}"
            );
            let step: Step = next(&record, &state, &config, &[]);
            let reached = json!({ "state": to_json(&state), "step": step_json(&step) });
            assert_eq!(
                Some(&fingerprint(&reached)),
                digest.next(),
                "round {round}, deploy checks {deploy_checks}: {reached}"
            );
        }
    }
    assert!(digest.next().is_none());
}
