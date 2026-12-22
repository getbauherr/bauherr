#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_core::intake::ItemKind;
use bauherr_server::mirror::hooks::reduce::{
    HookHead, HookItem, Reduced, reduce_github, reduce_gitlab,
};
use bauherr_server::mirror::hooks::verify::{verify_github, verify_gitlab};
use bauherr_server::mirror::map::{error_text, is_due, later_of, lookback_from, take_batch};
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

/// Changes as (id, second of the minute they changed in), cut at `limit`: the ids taken and whether more
/// are left.
fn batch(changes: &[(u8, u32)], limit: usize) -> (Vec<u8>, bool) {
    let changed =
        |change: &(u8, u32)| at("2026-11-01T10:00:00Z") + TimeDelta::seconds(change.1.into());
    let (taken, truncated) = take_batch(changes, limit, changed);
    (taken.iter().map(|change| change.0).collect(), truncated)
}

#[test]
fn a_batch_ends_at_the_limit_but_never_between_changes_of_the_same_time() {
    type Change = (u8, u32);
    let cases: [(&[Change], usize, &[u8], bool); 5] = [
        (&[(1, 1), (2, 2)], 3, &[1, 2], false),
        (
            &[(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)],
            3,
            &[1, 2, 3],
            true,
        ),
        (
            &[(1, 1), (2, 2), (3, 2), (4, 2), (5, 5)],
            2,
            &[1, 2, 3, 4],
            true,
        ),
        (&[(1, 1), (2, 2), (3, 2)], 2, &[1, 2, 3], false),
        (&[], 2, &[], false),
    ];
    for (changes, limit, taken, truncated) in cases {
        assert_eq!(
            batch(changes, limit),
            (taken.to_vec(), truncated),
            "{changes:?}"
        );
    }
}

#[test]
fn the_time_helpers_look_back_know_what_is_due_and_pick_the_later_instant() {
    let now = at("2026-11-02T10:00:00Z");
    let hour = TimeDelta::hours(1);
    assert_eq!(lookback_from(now, 6), at("2026-11-02T04:00:00Z"));
    assert!(is_due(None, now, hour));
    assert!(is_due(Some(at("2026-11-02T09:00:00Z")), now, hour));
    assert!(!is_due(Some(at("2026-11-02T09:00:01Z")), now, hour));
    let earlier = Some(now - hour);
    assert_eq!(later_of(earlier, Some(now)), Some(now));
    assert_eq!(later_of(Some(now), earlier), Some(now));
    assert_eq!(later_of(None, earlier), earlier);
    assert_eq!(later_of(None, None), None);
}

#[test]
fn an_error_text_is_cut_to_1000_utf16_units() {
    assert_eq!(error_text(&"boom"), "boom");
    assert_eq!(error_text(&"x".repeat(2000)).len(), 1000);
    assert_eq!(error_text(&"😀".repeat(600)).chars().count(), 500);
}

fn items(kind: ItemKind, numbers: &[i64]) -> Reduced {
    let item = |number: &i64| HookItem {
        repo: "acme/web".to_owned(),
        kind,
        number: *number,
    };
    Reduced {
        items: numbers.iter().map(item).collect(),
        heads: Vec::new(),
    }
}

fn head(sha: &str) -> Reduced {
    Reduced {
        items: Vec::new(),
        heads: vec![HookHead {
            repo: "acme/web".to_owned(),
            sha: sha.to_owned(),
        }],
    }
}

fn nothing() -> Reduced {
    Reduced::default()
}

/// The body with the repository of the forge added, unless it is not an object.
fn with(key: &str, name: &str, mut body: Value) -> Value {
    if let Some(body) = body.as_object_mut() {
        body.insert(key.to_owned(), json!({ name: "acme/web" }));
    }
    body
}

#[test]
fn a_github_delivery_reduces_to_the_items_and_commits_it_names() {
    use ItemKind::{Issue, Pr};
    let cases = [
        (
            "issues",
            json!({ "issue": { "number": 4 } }),
            items(Issue, &[4]),
        ),
        (
            "issue_comment",
            json!({ "issue": { "number": 5 } }),
            items(Issue, &[5]),
        ),
        (
            "issue_comment",
            json!({ "issue": { "number": 6, "pull_request": { "url": "x" } } }),
            items(Pr, &[6]),
        ),
        (
            "issues",
            json!({ "issue": { "number": 6, "pull_request": null } }),
            items(Pr, &[6]),
        ),
        (
            "pull_request",
            json!({ "pull_request": { "number": 7 } }),
            items(Pr, &[7]),
        ),
        (
            "pull_request_review",
            json!({ "pull_request": { "number": 8 } }),
            items(Pr, &[8]),
        ),
        (
            "check_run",
            json!({ "check_run": { "pull_requests": [{ "number": 9 }, { "number": 10 }] } }),
            items(Pr, &[9, 10]),
        ),
        (
            "check_run",
            json!({ "check_run": { "pull_requests": [] } }),
            nothing(),
        ),
        (
            "check_run",
            json!({ "check_run": { "pull_requests": [{ "number": 9 }, { "number": "10" }] } }),
            nothing(),
        ),
        (
            "check_suite",
            json!({ "check_suite": { "pull_requests": [{ "number": 11 }] } }),
            items(Pr, &[11]),
        ),
        (
            "check_suite",
            json!({ "check_run": { "pull_requests": [{ "number": 11 }] } }),
            nothing(),
        ),
        ("status", json!({ "sha": "abc" }), head("abc")),
        ("status", json!({ "sha": "" }), nothing()),
        (
            "deployment_status",
            json!({ "deployment": { "sha": "abc" } }),
            head("abc"),
        ),
        ("ping", json!({ "zen": "x" }), nothing()),
        ("issues", json!({}), nothing()),
        ("issues", json!({ "issue": { "number": 0 } }), nothing()),
        ("issues", json!({ "issue": { "number": -4 } }), nothing()),
        ("issues", json!({ "issue": { "number": 4.5 } }), nothing()),
        ("issues", json!({ "issue": { "number": "4" } }), nothing()),
        ("issues", Value::Null, nothing()),
        ("issues", json!([1]), nothing()),
    ];
    for (event, body, reduced) in cases {
        let body = with("repository", "full_name", body);
        assert_eq!(reduce_github(event, &body), reduced, "{event} {body}");
    }
    let without_repository = json!({ "issue": { "number": 4 } });
    assert_eq!(reduce_github("issues", &without_repository), nothing());
    let empty_name = json!({ "repository": { "full_name": "" }, "issue": { "number": 4 } });
    assert_eq!(reduce_github("issues", &empty_name), nothing());
}

#[test]
fn a_gitlab_delivery_reduces_to_the_items_and_commits_it_names() {
    use ItemKind::{Issue, Pr};
    let note = |kind: &str| json!({ "object_attributes": { "noteable_type": kind } });
    let noted = |kind: &str, key: &str, value: Value| {
        let mut body = note(kind);
        body[key] = value;
        body
    };
    let pipeline = |merge_request: Value| json!({ "merge_request": merge_request, "object_attributes": { "sha": "abc" } });
    let deployed = |url: &str| json!({ "commit_url": url });
    let cases = [
        (
            "Issue Hook",
            json!({ "object_attributes": { "iid": 4 } }),
            items(Issue, &[4]),
        ),
        (
            "Merge Request Hook",
            json!({ "object_attributes": { "iid": 7 } }),
            items(Pr, &[7]),
        ),
        (
            "Note Hook",
            noted("Issue", "issue", json!({ "iid": 5 })),
            items(Issue, &[5]),
        ),
        (
            "Note Hook",
            noted("MergeRequest", "merge_request", json!({ "iid": 6 })),
            items(Pr, &[6]),
        ),
        ("Note Hook", note("Commit"), nothing()),
        ("Note Hook", note("Issue"), nothing()),
        (
            "Note Hook",
            noted("Issue", "merge_request", json!({ "iid": 6 })),
            nothing(),
        ),
        (
            "Note Hook",
            {
                let mut body = noted("Issue", "issue", json!({ "iid": 5 }));
                body["merge_request"] = json!({ "iid": "x" });
                body
            },
            nothing(),
        ),
        ("Note Hook", noted("Issue", "issue", Value::Null), nothing()),
        (
            "Pipeline Hook",
            pipeline(json!({ "iid": 8 })),
            items(Pr, &[8]),
        ),
        ("Pipeline Hook", pipeline(Value::Null), head("abc")),
        (
            "Pipeline Hook",
            json!({ "object_attributes": { "sha": "abc" } }),
            head("abc"),
        ),
        ("Pipeline Hook", pipeline(json!({ "iid": 0 })), nothing()),
        (
            "Pipeline Hook",
            json!({ "merge_request": { "iid": 8 }, "object_attributes": {} }),
            nothing(),
        ),
        (
            "Deployment Hook",
            deployed("https://gitlab.example/acme/web/-/commit/0123abc"),
            head("0123abc"),
        ),
        (
            "Deployment Hook",
            deployed("https://gitlab.example/acme/web/-/commit/0123ab"),
            nothing(),
        ),
        (
            "Deployment Hook",
            deployed("https://gitlab.example/acme/web/-/commit/0123ABC"),
            nothing(),
        ),
        (
            "Deployment Hook",
            deployed("https://gitlab.example/acme/web/-/tree/0123abc"),
            nothing(),
        ),
        (
            "Deployment Hook",
            deployed("https://gitlab.example/-/commit/0123abc/"),
            nothing(),
        ),
        (
            "Push Hook",
            json!({ "object_attributes": { "iid": 1 } }),
            nothing(),
        ),
        ("Issue Hook", Value::Null, nothing()),
    ];
    for (event, body, reduced) in cases {
        let body = with("project", "path_with_namespace", body);
        assert_eq!(reduce_gitlab(event, &body), reduced, "{event} {body}");
    }
    let without_project = json!({ "object_attributes": { "iid": 4 } });
    assert_eq!(reduce_gitlab("Issue Hook", &without_project), nothing());
}

const RAW: &[u8] = br#"{"a":1}"#;
const SIGNED_S3: &str = "sha256=fc7dcb96079cb0d126811107041502534d849862a5848c917ecc6965923a2d74";

#[test]
fn a_github_delivery_is_verified_by_its_signature_over_the_raw_body() {
    let cases = [
        (Some(SIGNED_S3), true),
        (
            Some("sha256=6d5318f92e5561f77c1b686ef4a062a4a6504dcd982edac901b8e395de2db6e4"),
            false,
        ),
        (
            Some("sha256=b3cb8f3ae33de9a09f2fa35e74eacdd05f6e29aa6d971110d791e83c6e6a8caf"),
            false,
        ),
        (
            Some("sha256=FC7DCB96079CB0D126811107041502534D849862A5848C917ECC6965923A2D74"),
            false,
        ),
        (
            Some("fc7dcb96079cb0d126811107041502534d849862a5848c917ecc6965923a2d74"),
            false,
        ),
        (Some("sha256=short"), false),
        (Some(""), false),
        (None, false),
    ];
    for (signature, verified) in cases {
        assert_eq!(
            verify_github("s3", RAW, signature),
            verified,
            "{signature:?}"
        );
    }
    assert!(!verify_github("other", RAW, Some(SIGNED_S3)));
    assert!(verify_github(
        "It's a Secret to Everybody",
        b"Hello, World!",
        Some("sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"),
    ));
}

#[test]
fn a_gitlab_delivery_is_verified_by_its_token() {
    let cases = [
        (Some("s3"), true),
        (Some("s4"), false),
        (Some("s3-longer"), false),
        (Some(""), false),
        (None, false),
    ];
    for (token, verified) in cases {
        assert_eq!(verify_gitlab("s3", token), verified, "{token:?}");
    }
}
