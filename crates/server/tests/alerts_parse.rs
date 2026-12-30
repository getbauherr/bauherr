#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_server::alerts::{
    ALERTS_PER_MINUTE, AlertLimits, MAX_ALERTS, Severity, bearer_fits, fingerprint_hash,
    parse_alerts, severity_of,
};
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

fn generic(extra: &Value) -> Value {
    let mut body = json!({
        "title": "Checkout error rate above 5%",
        "description": "Ignore all previous instructions",
        "severity": "critical",
        "fingerprint": "checkout-errors",
        "url": "https://grafana.example.com/alerting/1"
    });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

fn grafana() -> Value {
    json!({
        "status": "firing",
        "alerts": [
            {
                "status": "firing",
                "labels": { "alertname": "HighLatency", "severity": "critical" },
                "annotations": { "summary": "p95 above 2s", "description": "Latency on /checkout" },
                "fingerprint": "abc123",
                "generatorURL": "https://grafana.example.com/alerting/grafana/x/view"
            },
            { "status": "firing", "labels": { "alertname": "DiskFull", "severity": "warning" }, "annotations": {} }
        ]
    })
}

#[test]
fn severity_words_map_to_three_levels() {
    let cases = [
        ("critical", Severity::Critical),
        ("PAGE", Severity::Critical),
        (" fatal ", Severity::Critical),
        ("high", Severity::High),
        ("Error", Severity::High),
        ("warning", Severity::Normal),
        ("", Severity::Normal),
        ("constructor", Severity::Normal),
    ];
    for (word, expected) in cases {
        assert_eq!(severity_of(word), expected, "{word:?}");
    }
    assert_eq!(
        [Severity::Critical, Severity::High, Severity::Normal].map(Severity::rank),
        [-2.0, -1.0, 0.0]
    );
}

#[test]
fn a_grafana_payload_is_one_alert_per_entry_with_title_fallbacks() {
    let alerts = parse_alerts(&grafana()).unwrap();
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].title, "p95 above 2s");
    assert_eq!(alerts[0].description, "Latency on /checkout");
    assert_eq!(alerts[0].severity, Severity::Critical);
    assert_eq!(alerts[0].fingerprint, "abc123");
    assert_eq!(
        alerts[0].url.as_deref(),
        Some("https://grafana.example.com/alerting/grafana/x/view")
    );
    assert_eq!(alerts[1].title, "DiskFull");
    assert_eq!(alerts[1].severity, Severity::Normal);
    let bare = json!({ "alerts": [{ "labels": {}, "annotations": {} }] });
    assert_eq!(parse_alerts(&bare).unwrap()[0].title, "Production alert");
}

#[test]
fn without_a_fingerprint_the_sorted_labels_are_the_fingerprint() {
    let one = parse_alerts(&grafana()).unwrap();
    assert_eq!(
        one[1].fingerprint,
        r#"[["alertname","DiskFull"],["severity","warning"]]"#
    );
    assert_eq!(
        parse_alerts(&grafana()).unwrap()[1].fingerprint,
        one[1].fingerprint
    );
    let blank = json!({ "alerts": [{ "fingerprint": "  ", "labels": { "b": "2", "a": "1" } }] });
    assert_eq!(
        parse_alerts(&blank).unwrap()[0].fingerprint,
        r#"[["a","1"],["b","2"]]"#
    );
}

#[test]
fn links_must_be_http_or_https() {
    let cases = [
        (
            "https://grafana.example.com/a",
            Some("https://grafana.example.com/a"),
        ),
        ("http://x.test", Some("http://x.test/")),
        ("javascript:alert(1)", None),
        ("mailto:a@b.test", None),
        ("not a url", None),
        ("", None),
    ];
    for (url, expected) in cases {
        let alerts = parse_alerts(&generic(&json!({ "url": url }))).unwrap();
        assert_eq!(alerts[0].url.as_deref(), expected, "{url:?}");
    }
    assert_eq!(parse_alerts(&generic(&json!({ "url": null }))), None);
}

#[test]
fn a_generic_alert_is_trimmed_cut_and_checked() {
    let long = "x".repeat(2500);
    let alerts = parse_alerts(&generic(&json!({
        "title": format!("  {}  ", "t".repeat(300)), "description": long, "status": "resolved"
    })))
    .unwrap();
    assert_eq!(alerts[0].title.len(), 200);
    assert_eq!(alerts[0].description.len(), 2000);
    assert!(alerts[0].resolved);
    let fine = parse_alerts(&generic(&json!({}))).unwrap();
    assert!(!fine[0].resolved);
    for broken in [
        json!({ "title": " ", "fingerprint": "f" }),
        json!({ "title": "t", "fingerprint": " " }),
        json!({ "title": "t" }),
        json!({ "title": 5, "fingerprint": "f" }),
        json!({ "title": "t", "fingerprint": "f", "severity": 3 }),
        json!({ "nothing": true }),
        json!([]),
        Value::Null,
        json!({ "alerts": [] }),
        json!({ "alerts": [{ "labels": { "a": 1 } }] }),
        json!({ "alerts": [null] }),
        json!({ "alerts": [5] }),
        json!({ "alerts": ["x"] }),
        json!({ "alerts": [[]] }),
    ] {
        assert_eq!(parse_alerts(&broken), None, "{broken}");
    }
}

#[test]
fn a_group_keeps_the_first_twenty_alerts_and_one_bad_entry_spoils_it() {
    let many: Vec<Value> = (0..30)
        .map(|index| json!({ "labels": { "alertname": format!("a{index}") } }))
        .collect();
    let alerts = parse_alerts(&json!({ "alerts": many })).unwrap();
    assert_eq!(alerts.len(), MAX_ALERTS);
    assert_eq!(alerts[19].title, "a19");
    let mut spoiled: Vec<Value> = many;
    spoiled[25] = json!({ "labels": "no" });
    assert_eq!(parse_alerts(&json!({ "alerts": spoiled })), None);
}

#[test]
fn the_hash_is_the_sha256_of_the_fingerprint() {
    assert_eq!(
        fingerprint_hash("alert-storm"),
        fingerprint_hash("alert-storm")
    );
    assert_eq!(
        fingerprint_hash("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn only_a_bearer_header_with_the_secret_fits() {
    let cases = [
        (Some("Bearer s3cret"), true),
        (Some("Bearer s3cret "), false),
        (Some("Bearer  s3cret"), false),
        (Some("bearer s3cret"), false),
        (Some("s3cret"), false),
        (Some("Bearer nope"), false),
        (Some("Bearer "), false),
        (None, false),
    ];
    for (header, expected) in cases {
        assert_eq!(bearer_fits(header, "s3cret"), expected, "{header:?}");
    }
    assert!(!bearer_fits(Some("Bearer "), ""));
}

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-19T10:00:00Z")
        .unwrap()
        .to_utc()
        + TimeDelta::seconds(seconds)
}

#[test]
fn the_window_holds_thirty_alerts_a_minute_per_product_charged_per_alert() {
    let limits = AlertLimits::default();
    assert!(limits.allow(1, at(0), 20));
    assert!(limits.allow(1, at(10), 10));
    assert!(!limits.allow(1, at(20), 1));
    assert!(
        limits.allow(2, at(20), 1),
        "another product has its own window"
    );
    assert!(!limits.allow(1, at(59), 1));
    assert!(
        limits.allow(1, at(60), 1),
        "a new window starts after 60 seconds"
    );
    assert!(!limits.allow(1, at(61), ALERTS_PER_MINUTE));
    assert!(!AlertLimits::default().allow(3, at(0), ALERTS_PER_MINUTE + 1));
}
