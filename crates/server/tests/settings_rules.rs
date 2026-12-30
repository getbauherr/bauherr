#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_server::config::Secret;
use bauherr_server::settings::connections::{ForgeInput, forge_config, web_origin};
use bauherr_server::settings::guards::tickets_message;
use bauherr_server::settings::path_sets::{PathSets, format_path_sets, parse_path_sets};
use bauherr_server::settings::sections::{
    names_in, parse_executor, parse_gates, parse_intake, parse_proof, parse_release_mode,
};
use bauherr_server::settings::workspaces::slug_of;
use bauherr_server::settings::{Error, Form};
use serde_json::json;

fn said(error: &Error) -> Vec<String> {
    match error {
        Error::Fields(fields) => fields
            .iter()
            .map(|f| format!("{}: {}", f.path, f.message))
            .collect(),
        other => vec![other.to_string()],
    }
}

fn form(pairs: &[(&str, &str)]) -> Form {
    pairs
        .iter()
        .fold(Form::default(), |form, (k, v)| form.with(k, v))
}

fn intake(overrides: &[(&str, &str)]) -> Form {
    let mut base = vec![
        ("excludedLabels", "bauherr:someday"),
        ("outsideIssuesPerDay", "5"),
        ("reporterRemindDays", "7"),
        ("reporterSilentDays", "21"),
    ];
    base.retain(|(k, _)| !overrides.iter().any(|(o, _)| o == k));
    base.extend_from_slice(overrides);
    form(&base)
}

#[test]
fn intake_ranges_and_order() {
    type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str]);
    let cases: [Case; 7] = [
        (&[], &[]),
        (
            &[("outsideIssuesPerDay", "0")],
            &["outsideIssuesPerDay: Enter a whole number from 1 to 50."],
        ),
        (
            &[("outsideIssuesPerDay", "51")],
            &["outsideIssuesPerDay: Enter a whole number from 1 to 50."],
        ),
        (
            &[("reporterRemindDays", "91")],
            &["reporterRemindDays: Enter a whole number from 1 to 90."],
        ),
        (
            &[("reporterSilentDays", "1.5")],
            &["reporterSilentDays: Enter a whole number from 1 to 90."],
        ),
        (
            &[("reporterRemindDays", "7"), ("reporterSilentDays", "7")],
            &["reporterSilentDays: Silence counts after the reminder: use more days."],
        ),
        (
            &[("reporterRemindDays", ""), ("reporterSilentDays", "x")],
            &[
                "reporterRemindDays: Enter a whole number from 1 to 90.",
                "reporterSilentDays: Enter a whole number from 1 to 90.",
            ],
        ),
    ];
    for (overrides, expected) in cases {
        let got = parse_intake(&intake(overrides))
            .map(|_| ())
            .map_err(|e| said(&e));
        if expected.is_empty() {
            assert!(got.is_ok(), "{overrides:?}");
        } else {
            assert_eq!(got.unwrap_err(), expected, "{overrides:?}");
        }
    }
}

#[test]
fn intake_labels_are_trimmed_and_unique() {
    let change = parse_intake(&intake(&[("excludedLabels", " a, b ,a,,c ")])).unwrap();
    assert_eq!(change.intake_excluded_labels.unwrap(), ["a", "b", "c"]);
    assert_eq!(names_in(" x ,, x,y"), ["x", "y"]);
    let long = "a".repeat(101);
    let error = parse_intake(&intake(&[("excludedLabels", &long)])).unwrap_err();
    assert_eq!(
        said(&error),
        ["excludedLabels: A label is at most 100 characters."]
    );
}

#[test]
fn proof_section() {
    let ok = parse_proof(&form(&[
        ("requiredChecks", "ci, lint"),
        ("deployChecks", ""),
        ("deployWaitMinutes", "60"),
        ("stagingUrl", "https://staging.example.com"),
    ]))
    .unwrap();
    assert_eq!(ok.required_checks.as_deref(), Some("ci, lint"));
    assert_eq!(ok.deploy_checks.as_deref(), Some(""));
    let cases = [
        (
            "deployWaitMinutes",
            "4",
            "deployWaitMinutes: Enter a whole number from 5 to 1440.",
        ),
        (
            "deployWaitMinutes",
            "1441",
            "deployWaitMinutes: Enter a whole number from 5 to 1440.",
        ),
        (
            "stagingUrl",
            "ftp://x",
            "stagingUrl: Enter an address starting with https://.",
        ),
        (
            "stagingUrl",
            "not a url",
            "stagingUrl: Enter an address starting with https://.",
        ),
    ];
    for (key, value, expected) in cases {
        let mut pairs = vec![("deployWaitMinutes", "60")];
        pairs.retain(|(k, _)| *k != key);
        pairs.push((key, value));
        let error = parse_proof(&form(&pairs)).unwrap_err();
        assert_eq!(said(&error), [expected], "{key}={value}");
    }
}

#[test]
fn gates_risk_areas_must_be_path_sets() {
    let sets: PathSets = parse_path_sets("auth: src/auth/**\nbilling:").unwrap();
    let base = [("backlogBriefLimit", "5"), ("autoAcceptMaxSendBack", "10")];
    let with = |areas: &[&str]| {
        areas
            .iter()
            .fold(form(&base).with("autoAccept", "on"), |f, a| {
                f.with("riskAreas", a)
            })
    };
    let change = parse_gates(&with(&["auth", "auth", "billing"]), &sets).unwrap();
    assert_eq!(change.risk_areas.unwrap(), ["auth", "billing"]);
    assert_eq!(change.auto_accept, Some(true));
    let error = parse_gates(&with(&["auth", "nope", "x"]), &sets).unwrap_err();
    assert_eq!(
        said(&error),
        ["riskAreas: nope, x is not one of the path sets."]
    );
    let error = parse_gates(
        &form(&[("backlogBriefLimit", "0"), ("autoAcceptMaxSendBack", "101")]),
        &sets,
    )
    .unwrap_err();
    assert_eq!(
        said(&error),
        [
            "backlogBriefLimit: Enter a whole number from 1 to 50.",
            "autoAcceptMaxSendBack: Enter a whole number from 0 to 100."
        ]
    );
}

#[test]
fn executor_and_release_mode_choices() {
    assert_eq!(
        parse_executor(&form(&[("executor", "runner")]))
            .unwrap()
            .executor
            .as_deref(),
        Some("runner")
    );
    assert_eq!(
        said(&parse_executor(&form(&[("executor", "x")])).unwrap_err()),
        ["executor: Choose a session or the Runner."]
    );
    assert_eq!(
        parse_release_mode(&form(&[("releaseMode", "direct")]))
            .unwrap()
            .release_mode
            .as_deref(),
        Some("direct")
    );
    assert_eq!(
        said(&parse_release_mode(&form(&[])).unwrap_err()),
        ["releaseMode: Choose how releases happen."]
    );
}

#[test]
fn path_sets_round_trip_and_errors() {
    let sets = parse_path_sets("  auth: src/auth/**, lib/**\n\ndocs:\nui").unwrap();
    insta::assert_snapshot!(format_path_sets(&sets), @r"
    auth: src/auth/**, lib/**
    docs:
    ui:
    ");
    assert_eq!(parse_path_sets(&format_path_sets(&sets)).unwrap(), sets);
    let cases = [
        (
            "Auth: x",
            "\"Auth\" is not a set name: use lowercase letters, digits and dashes, then a colon and the paths.",
        ),
        (
            "1a: x",
            "\"1a\" is not a set name: use lowercase letters, digits and dashes, then a colon and the paths.",
        ),
        ("a: x\na: y", "The set a is listed twice."),
        (
            "a: x y",
            "Paths of a must be separated by commas and contain no spaces.",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(parse_path_sets(text).unwrap_err(), expected, "{text}");
    }
}

#[test]
fn gitlab_origin_must_be_https() {
    let cases = [
        ("github", json!({}), Ok("https://github.com")),
        ("gitlab", json!({}), Ok("https://gitlab.com")),
        (
            "gitlab",
            json!({"baseUrl": "https://git.example.com/sub/"}),
            Ok("https://git.example.com/sub"),
        ),
        (
            "gitlab",
            json!({"baseUrl": "http://git.example.com"}),
            Err("the GitLab base URL must be https"),
        ),
        ("gitlab", json!({"baseUrl": "nope"}), Err("Invalid URL")),
    ];
    for (kind, config, expected) in cases {
        let got = web_origin(kind, &config).map_err(|e| e.to_string());
        assert_eq!(
            got,
            expected.map(str::to_owned).map_err(str::to_owned),
            "{config}"
        );
    }
}

fn github(auth: &str, app: &str, installation: &str, secret: &str) -> ForgeInput {
    ForgeInput {
        kind: "github".into(),
        name: "GitHub".into(),
        auth: auth.into(),
        app_id: app.into(),
        installation_id: installation.into(),
        secret: Secret::new(secret),
        ..ForgeInput::default()
    }
}

#[test]
fn github_forge_config() {
    let app = json!({"appId": "1", "installationId": "2", "apiUrl": "https://ghe/api"});
    let token_before = json!({"apiUrl": "https://ghe/api"});
    assert_eq!(
        forge_config(None, &github("app", "12", "34", "key")).unwrap(),
        json!({"appId": "12", "installationId": "34"})
    );
    assert_eq!(
        forge_config(Some(&token_before), &github("token", "", "", "t")).unwrap(),
        token_before
    );
    assert_eq!(
        forge_config(Some(&app), &github("app", "5", "6", "")).unwrap(),
        json!({"appId": "5", "installationId": "6", "apiUrl": "https://ghe/api"})
    );
    let cases = [
        (
            None,
            github("app", "", "x", ""),
            vec![
                "appId: Enter the number shown in GitHub.",
                "installationId: Enter the number shown in GitHub.",
                "secret: Paste the App private key.",
            ],
        ),
        (
            Some(&app),
            github("token", "", "", ""),
            vec!["secret: Enter a personal access token."],
        ),
    ];
    for (before, input, expected) in cases {
        assert_eq!(said(&forge_config(before, &input).unwrap_err()), expected);
    }
}

#[test]
fn gitlab_forge_config_keeps_only_the_origin() {
    let input = ForgeInput {
        kind: "gitlab".into(),
        base_url: "https://git.example.com/".into(),
        ..ForgeInput::default()
    };
    assert_eq!(
        forge_config(None, &input).unwrap(),
        json!({"baseUrl": "https://git.example.com"})
    );
}

#[test]
fn ticket_sentence_is_singular_for_one() {
    assert_eq!(
        tickets_message(1),
        "This Product has 1 ticket and cannot be deleted."
    );
    assert_eq!(
        tickets_message(3),
        "This Product has 3 tickets and cannot be deleted."
    );
}

#[test]
fn slugs_from_names() {
    for (name, slug) in [
        ("Acme Shop", "acme-shop"),
        ("  Über--Shop! ", "ber-shop"),
        ("A_b", "a-b"),
    ] {
        assert_eq!(slug_of(name), slug, "{name}");
    }
}
