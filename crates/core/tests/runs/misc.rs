use bauherr_core::lifecycle::Role;
use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge, empty_record};
use bauherr_core::runs::attach::{ProofFields, Upload, input_issues};
use bauherr_core::runs::cost::{
    CostRun, GatewayRequest, RunLink, attribute, outside_runs, split_model,
};
use bauherr_core::runs::role_view::record_for;
use bauherr_core::runs::schema::{DEFAULT_TIER, Tier};
use bauherr_core::runs::tiers::{PackTiers, tier_in};
use chrono::{DateTime, TimeDelta, Utc};

fn t(minutes: i64) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-01T00:00:00Z")
        .unwrap()
        .to_utc()
        + TimeDelta::minutes(minutes)
}

#[test]
fn the_builder_keeps_its_handoff_and_the_checkers_do_not_see_it() {
    let source = RecordSource {
        forge: SourceForge::Github,
        repo: "acme/app".to_owned(),
        number: 1,
        reporter: "maria".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    };
    let mut record = empty_record(source, RecordType::Change);
    record.handoff = "I did it".to_owned();
    assert_eq!(record_for(Role::Builder, &record).handoff, "I did it");
    for role in [Role::Verifier, Role::Reviewer] {
        assert_eq!(record_for(role, &record).handoff, "");
    }
}

#[test]
fn tiers_come_from_the_pack_and_default_to_standard() {
    let pack: PackTiers = serde_yaml_ng::from_str("roles:\n  builder: {tier: cheap}\n").unwrap();
    assert_eq!(tier_in(&pack, Role::Builder), Tier::Cheap);
    assert_eq!(tier_in(&pack, Role::Verifier), DEFAULT_TIER);
    assert_eq!(DEFAULT_TIER, Tier::Standard);
}

#[test]
fn the_real_pack_names_a_tier_for_every_role() {
    let text =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../pack/pack.yaml"))
            .unwrap();
    let pack: PackTiers = serde_yaml_ng::from_str(&text).unwrap();
    let tiers: Vec<Tier> = [Role::Builder, Role::Verifier, Role::Reviewer]
        .map(|role| tier_in(&pack, role))
        .to_vec();
    assert_eq!(tiers, [Tier::Standard, Tier::Strong, Tier::Strong]);
}

fn fields(kind: &str) -> ProofFields<'_> {
    ProofFields {
        kind,
        criterion: None,
        sha: None,
        body: None,
        url: None,
        upload: None,
        screen: None,
        width: None,
    }
}

#[test]
fn proof_fields_must_form_exactly_one_kind_of_proof() {
    let png = || {
        Some(Upload {
            content_type: "image/png",
        })
    };
    let html = || {
        Some(Upload {
            content_type: "text/html",
        })
    };
    let ok_cases: Vec<ProofFields> = vec![
        ProofFields {
            criterion: Some("c1"),
            body: Some("text"),
            ..fields("note")
        },
        ProofFields {
            criterion: Some("c1"),
            upload: png(),
            ..fields("screenshot")
        },
        ProofFields {
            upload: html(),
            ..fields("mockup")
        },
        ProofFields {
            upload: png(),
            screen: Some("home"),
            width: Some(1280),
            sha: Some("abc"),
            ..fields("before")
        },
    ];
    for case in &ok_cases {
        assert_eq!(input_issues(case), Vec::<&str>::new(), "{}", case.kind);
    }
    assert_eq!(
        input_issues(&fields("note")),
        ["give exactly one of body, url and upload"]
    );
    let both = ProofFields {
        body: Some("a"),
        url: Some("u"),
        ..fields("note")
    };
    assert_eq!(
        input_issues(&both),
        ["give exactly one of body, url and upload"]
    );
    let page = ProofFields {
        upload: html(),
        ..fields("screenshot")
    };
    assert_eq!(input_issues(&page), ["only a mockup may be an HTML page"]);
    let screen = ProofFields {
        body: Some("a"),
        screen: Some("home"),
        ..fields("note")
    };
    assert_eq!(
        input_issues(&screen),
        ["a screen and a width belong to a before or after"]
    );
}

#[test]
fn gateway_model_names_split_into_model_and_connection() {
    let cases = [
        (Some("ws-1/conn/model-x"), ("model-x", Some("conn"))),
        (Some("sub/claude"), ("claude", None)),
        (Some("plain"), ("plain", None)),
        (None, ("unknown", None)),
        (Some(""), ("unknown", None)),
    ];
    for (name, (model, connection)) in cases {
        assert_eq!(
            split_model(name),
            (model.to_owned(), connection.map(str::to_owned)),
            "{name:?}"
        );
    }
}

fn request(at: i64, session: Option<&str>, run: Option<&str>, cost: Option<f64>) -> GatewayRequest {
    GatewayRequest {
        at: t(at),
        cost,
        input_tokens: 10,
        output_tokens: 4,
        session: session.map(str::to_owned),
        run: run.map(str::to_owned),
        model: Some("sub/claude".to_owned()),
        failed: false,
    }
}

fn session_run(id: i64, from: i64, to: i64) -> CostRun {
    CostRun {
        id,
        link: RunLink::Session("s1".to_owned()),
        claimed_at: t(from),
        ended_at: t(to),
    }
}

#[test]
fn a_request_goes_to_the_run_holding_its_session_and_is_split_when_runs_overlap() {
    let runs = [session_run(1, 0, 10), session_run(2, 5, 20)];
    let measured = attribute(
        &runs,
        &[
            request(2, Some("s1"), None, Some(1.0)),
            request(6, Some("s1"), None, Some(1.0)),
        ],
    );
    assert_eq!(measured[&1].cost_usd, Some(1.5));
    assert_eq!(measured[&2].cost_usd, Some(0.5));
    assert_eq!(measured[&1].models[0].requests, 1.5);
}

#[test]
fn a_runner_request_names_its_run_and_an_unpriced_request_makes_the_run_unpriced() {
    let runs = [CostRun {
        id: 7,
        link: RunLink::Run,
        claimed_at: t(0),
        ended_at: t(1),
    }];
    let measured = attribute(&runs, &[request(50, None, Some("7"), None)]);
    assert_eq!(measured[&7].cost_usd, None);
    assert_eq!(measured[&7].input_tokens, 10.0);
    assert!(attribute(&runs, &[request(0, None, Some("8"), Some(1.0))]).is_empty());
}

#[test]
fn session_cost_outside_every_run_is_counted_per_day() {
    let runs = [session_run(1, 0, 10)];
    let days = outside_runs(
        &runs,
        &[
            request(5, Some("s1"), None, Some(1.0)),
            request(30, Some("s1"), None, Some(2.0)),
            request(31, None, None, Some(9.0)),
        ],
    );
    assert_eq!(days.len(), 1);
    assert_eq!(days["2026-11-01"], 2.0);
}

fn model_request(at: i64, cost: Option<f64>, model: &str, failed: bool) -> GatewayRequest {
    GatewayRequest {
        input_tokens: 100,
        output_tokens: 20,
        model: Some(model.to_owned()),
        failed,
        ..request(at, Some("s1"), None, cost)
    }
}

#[test]
fn a_failed_request_counts_in_requests_and_failed_and_keeps_its_cost() {
    let measured = attribute(
        &[session_run(1, 0, 10)],
        &[
            model_request(1, Some(0.5), "claude-sonnet-5-5", false),
            model_request(2, Some(0.25), "claude-sonnet-5-5", true),
            model_request(3, None, "claude-sonnet-5-5", true),
        ],
    );
    assert_eq!(measured[&1].cost_usd, Some(0.75));
    let [row] = measured[&1].models.as_slice() else {
        panic!("one model row")
    };
    assert_eq!(
        (
            row.requests,
            row.failed,
            row.cost_usd,
            row.input_tokens,
            row.output_tokens
        ),
        (3.0, 2.0, Some(0.75), 300.0, 60.0)
    );
}

#[test]
fn model_rows_split_per_model_and_connection_and_add_up_to_the_run_cost() {
    let runs = [session_run(1, 0, 20), session_run(2, 10, 30)];
    let measured = attribute(
        &runs,
        &[
            model_request(5, Some(1.0), "ws-alpha/openrouter/qwen3-coder", false),
            model_request(15, Some(1.0), "claude-sonnet-5-5", false),
            model_request(16, Some(2.0), "sub/claude-opus-5-5", false),
        ],
    );
    for id in [1, 2] {
        let found = &measured[&id];
        let sum: f64 = found
            .models
            .iter()
            .map(|row| row.cost_usd.unwrap_or(0.0))
            .sum();
        assert!(
            (sum - found.cost_usd.unwrap_or(-1.0)).abs() < 1e-9,
            "run {id}"
        );
    }
    let rows: Vec<(Option<&str>, &str)> = measured[&1]
        .models
        .iter()
        .map(|row| (row.connection.as_deref(), row.model.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            (Some("openrouter"), "qwen3-coder"),
            (None, "claude-sonnet-5-5"),
            (None, "claude-opus-5-5"),
        ]
    );
}

#[test]
fn an_unpriced_request_marks_its_model_unpriced_never_zero() {
    let measured = attribute(
        &[session_run(1, 0, 10)],
        &[
            model_request(1, Some(0.5), "claude-sonnet-5-5", false),
            model_request(2, None, "greenpt-large", false),
        ],
    );
    let row = |name: &str| {
        measured[&1]
            .models
            .iter()
            .find(|row| row.model == name)
            .unwrap()
    };
    assert_eq!(measured[&1].cost_usd, None);
    assert_eq!(row("greenpt-large").cost_usd, None);
    assert_eq!(row("claude-sonnet-5-5").cost_usd, Some(0.5));
}
