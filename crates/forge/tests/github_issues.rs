#![allow(clippy::unwrap_used, clippy::expect_used)]

mod github_support;

use bauherr_forge::{CloseReason, ForgeError, ForgeRead, ForgeWrite, IssueState, NewIssue};
use chrono::{TimeZone, Utc};
use github_support::{json, serve, status};
use serde_json::{Value, json};

fn issue(number: i64, extra: &Value) -> Value {
    let mut base = json!({
        "id": number * 100, "number": number, "html_url": "u", "title": "t", "body": "", "state": "open",
        "labels": [], "assignees": [], "user": {"login": "u"},
        "created_at": "2026-10-29T09:00:00Z", "updated_at": "2026-10-29T10:00:00Z",
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

#[tokio::test]
async fn poll_without_a_cursor_sends_no_since_and_drops_pull_requests() {
    let f = serve(|_, _, _| {
        json(&json!([
            issue(1, &json!({})),
            issue(
                2,
                &json!({"updated_at": "2026-10-29T11:00:00Z", "pull_request": {}})
            ),
        ]))
    })
    .await;
    let changes = f.github.poll_issues("o/r", None).await.unwrap();
    assert_eq!(changes.iter().map(|c| c.number).collect::<Vec<_>>(), [1]);
    assert_eq!(
        f.lines().await,
        ["GET /repos/o/r/issues?state=all&sort=updated&direction=asc&per_page=100"]
    );
}

#[tokio::test]
async fn poll_sends_since_in_utc_without_fractions() {
    let f = serve(|_, _, _| json(&json!([]))).await;
    let since = Utc.with_ymd_and_hms(2026, 10, 29, 12, 58, 0).unwrap()
        + chrono::Duration::milliseconds(250);
    f.github.poll_issues("o/r", Some(since)).await.unwrap();
    assert_eq!(
        f.lines().await,
        [
            "GET /repos/o/r/issues?state=all&sort=updated&direction=asc&per_page=100&since=2026-10-29T12%3A58%3A00Z"
        ]
    );
}

#[tokio::test]
async fn open_issues_skip_pull_requests_and_follow_the_next_link() {
    let f = serve(|_, target, _| {
        if target.contains("page=2") {
            json(&json!([issue(3, &json!({}))]))
        } else {
            json(&json!([
                issue(1, &json!({})),
                issue(2, &json!({"pull_request": {}}))
            ]))
            .insert_header(
                "link",
                "</repos/o/r/issues?state=open&per_page=100&page=2>; rel=\"next\"",
            )
        }
    })
    .await;
    let listed = f.github.list_open_issues("o/r").await.unwrap();
    assert_eq!(listed.iter().map(|i| i.number).collect::<Vec<_>>(), [1, 3]);
}

#[tokio::test]
async fn get_issue_reads_native_relations_only_from_the_same_repository() {
    let blockers = json!([
        {"number": 5, "repository_url": "https://api.github.com/repos/acme/other"},
        {"number": 6, "repository_url": "https://api.github.com/repos/O/R"},
    ]);
    let cases = [("acme/other", None), ("o/r", Some(7))];
    for (parent, expected) in cases {
        let blockers = blockers.clone();
        let f = serve(move |_, target, _| {
            if target.contains("blocked_by") {
                json(&blockers)
            } else {
                json(&issue(
                    1,
                    &json!({"parent_issue_url": format!("https://api.github.com/repos/{parent}/issues/7")}),
                ))
            }
        })
        .await;
        let got = f.github.get_issue("o/r", 1).await.unwrap();
        assert_eq!(got.parent, expected);
        assert_eq!(got.blocked_by, [6]);
    }
}

#[tokio::test]
async fn get_issue_merges_the_body_block_blockers_and_strips_the_block() {
    let body = "text\n\n<!-- bauherr:relations -->\nBlocked by: #6\nBlocked by: #12\nLink: https://x\n<!-- /bauherr:relations -->";
    let f = serve(move |_, target, _| {
        if target.contains("blocked_by") {
            json(&json!([{"number": 6, "repository_url": "https://api.github.com/repos/o/r"}]))
        } else {
            json(&issue(1, &json!({"body": body})))
        }
    })
    .await;
    let got = f.github.get_issue("o/r", 1).await.unwrap();
    assert_eq!(got.body, "text");
    assert_eq!(got.blocked_by, [6, 12]);
}

#[tokio::test]
async fn get_issue_maps_author_state_close_reason_and_tolerates_nulls() {
    let cases = [
        (
            json!({"state": "closed", "state_reason": "not_planned"}),
            Some(CloseReason::NotPlanned),
        ),
        (
            json!({"state": "closed", "state_reason": "duplicate"}),
            Some(CloseReason::Duplicate),
        ),
        (
            json!({"state": "closed", "state_reason": null}),
            Some(CloseReason::Completed),
        ),
        (json!({"state": "open", "state_reason": "reopened"}), None),
    ];
    for (state, expected) in cases {
        let mut wire = issue(
            1,
            &json!({"body": null, "user": {"login": "dependabot[bot]", "type": "Bot"}, "author_association": "MEMBER",
                "labels": ["a", {"name": "b"}], "assignees": [{"login": "x"}], "closed_at": null}),
        );
        wire["state"] = state["state"].clone();
        wire["state_reason"] = state["state_reason"].clone();
        let f = serve(move |_, target, _| {
            json(&if target.contains("blocked_by") {
                json!([])
            } else {
                wire.clone()
            })
        })
        .await;
        let got = f.github.get_issue("o/r", 1).await.unwrap();
        assert_eq!(got.close_reason, expected);
        assert_eq!(got.state == IssueState::Closed, expected.is_some());
        assert!(got.author_is_bot && got.author_trusted);
        assert_eq!(
            (got.author.as_str(), got.body.as_str()),
            ("dependabot[bot]", "")
        );
        assert_eq!(got.labels, ["a", "b"]);
        assert_eq!(got.assignees, ["x"]);
        assert_eq!(got.closed_at, None);
    }
}

#[tokio::test]
async fn create_issue_posts_then_reads_the_issue_back() {
    let f = serve(|method, target, _| match (method, target) {
        ("POST", "/repos/o/r/issues") => json(&json!({"number": 42})),
        (_, t) if t.contains("blocked_by") => json(&json!([])),
        _ => json(&issue(42, &json!({"title": "new"}))),
    })
    .await;
    let created = f
        .github
        .create_issue(
            "o/r",
            NewIssue {
                title: "new".into(),
                body: "b".into(),
                labels: vec!["x".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(created.number, 42);
    let calls = f.calls().await;
    assert_eq!(
        calls[0].body,
        json!({"title": "new", "body": "b", "labels": ["x"]})
    );
    assert_eq!(calls.len(), 3);
}

#[tokio::test]
async fn comments_are_listed_since_a_time_and_written_and_updated() {
    let comment = json!({"id": 9, "user": {"login": "bot"}, "body": "hi", "created_at": "2026-10-29T09:00:00Z"});
    let c = comment.clone();
    let f = serve(move |method, _, _| {
        if method == "GET" {
            json(&json!([c]))
        } else {
            json(&c)
        }
    })
    .await;
    let since = Utc.with_ymd_and_hms(2026, 10, 29, 8, 0, 0).unwrap();
    f.github
        .list_issue_comments("o/r", 4, Some(since))
        .await
        .unwrap();
    let wrote = f.github.comment_on_issue("o/r", 4, "hi").await.unwrap();
    let updated = f
        .github
        .update_issue_comment("o/r", 4, "9", "new")
        .await
        .unwrap();
    assert_eq!((wrote.id.as_str(), wrote.author.as_str()), ("9", "bot"));
    assert_eq!(wrote.updated_at, wrote.created_at);
    assert_eq!(updated.body, "hi");
    let calls = f.calls().await;
    assert_eq!(
        calls[0].target,
        "/repos/o/r/issues/4/comments?per_page=100&since=2026-10-29T08%3A00%3A00Z"
    );
    assert_eq!(
        calls[1..]
            .iter()
            .map(|c| format!("{} {} {}", c.method, c.target, c.body))
            .collect::<Vec<_>>(),
        [
            r#"POST /repos/o/r/issues/4/comments {"body":"hi"}"#,
            r#"PATCH /repos/o/r/issues/comments/9 {"body":"new"}"#,
        ]
    );
}

#[tokio::test]
async fn labels_are_added_in_one_call_and_removed_one_by_one_ignoring_404() {
    let f = serve(|method, target, _| {
        if method == "DELETE" && target.ends_with("/gone") {
            status(404)
        } else {
            json(&json!([]))
        }
    })
    .await;
    f.github
        .add_labels("o/r", 3, &["a".into(), "b c".into()])
        .await
        .unwrap();
    f.github
        .remove_labels("o/r", 3, &["gone".into(), "b c".into()])
        .await
        .unwrap();
    assert_eq!(
        f.lines().await,
        [
            "POST /repos/o/r/issues/3/labels",
            "DELETE /repos/o/r/issues/3/labels/gone",
            "DELETE /repos/o/r/issues/3/labels/b%20c",
        ]
    );
    assert_eq!(f.calls().await[0].body, json!({"labels": ["a", "b c"]}));
}

#[tokio::test]
async fn a_failing_label_removal_other_than_404_is_an_error() {
    let f = serve(|_, _, _| status(422)).await;
    let error = f
        .github
        .remove_labels("o/r", 3, &["a".into()])
        .await
        .unwrap_err();
    assert!(matches!(error, ForgeError::Rejected { status: 422, .. }));
}

#[tokio::test]
async fn close_sends_the_reason_and_reopen_sets_the_state_open() {
    let f = serve(|_, _, _| json(&json!({}))).await;
    f.github
        .close_issue("o/r", 7, CloseReason::NotPlanned)
        .await
        .unwrap();
    f.github.reopen_issue("o/r", 7).await.unwrap();
    let calls = f.calls().await;
    assert_eq!(
        calls
            .iter()
            .map(|c| format!("{} {} {}", c.method, c.target, c.body))
            .collect::<Vec<_>>(),
        [
            r#"PATCH /repos/o/r/issues/7 {"state":"closed","state_reason":"not_planned"}"#,
            r#"PATCH /repos/o/r/issues/7 {"state":"open"}"#,
        ]
    );
}

#[tokio::test]
async fn sub_issues_and_blockers_travel_by_global_id() {
    let f = serve(|_, _, _| json(&json!({"id": 777, "number": 5}))).await;
    f.github.add_sub_issue("o/r", 1, 5).await.unwrap();
    f.github.remove_sub_issue("o/r", 1, 5).await.unwrap();
    f.github.add_blocked_by("o/r", 2, 5).await.unwrap();
    f.github.remove_blocked_by("o/r", 2, 5).await.unwrap();
    let calls = f.calls().await;
    assert_eq!(
        calls
            .iter()
            .map(|c| format!("{} {} {}", c.method, c.target, c.body))
            .collect::<Vec<_>>(),
        [
            "GET /repos/o/r/issues/5 null",
            r#"POST /repos/o/r/issues/1/sub_issues {"sub_issue_id":777}"#,
            "GET /repos/o/r/issues/5 null",
            r#"DELETE /repos/o/r/issues/1/sub_issue {"sub_issue_id":777}"#,
            "GET /repos/o/r/issues/5 null",
            r#"POST /repos/o/r/issues/2/dependencies/blocked_by {"issue_id":777}"#,
            "GET /repos/o/r/issues/5 null",
            "DELETE /repos/o/r/issues/2/dependencies/blocked_by/777 null",
        ]
    );
}

#[tokio::test]
async fn a_second_parent_is_refused_by_the_forge_and_passed_on() {
    let f = serve(|method, _, _| {
        if method == "POST" {
            wiremock::ResponseTemplate::new(422)
                .set_body_string("Sub issue may only have one parent")
        } else {
            json(&json!({"id": 1}))
        }
    })
    .await;
    let error = f.github.add_sub_issue("o/r", 1, 5).await.unwrap_err();
    assert!(
        matches!(&error, ForgeError::Rejected { message, status: 422 } if message.contains("one parent"))
    );
}

#[tokio::test]
async fn null_lists_and_times_read_like_missing_fields() {
    let f = serve(|_, target, _| {
        json(&if target.contains("blocked_by") {
            json!([])
        } else {
            issue(
                1,
                &json!({"assignees": null, "labels": null, "title": null, "updated_at": null, "user": null}),
            )
        })
    })
    .await;
    let got = f.github.get_issue("o/r", 1).await.unwrap();
    assert!(got.assignees.is_empty() && got.labels.is_empty());
    assert_eq!(got.title, "");
    assert_eq!(got.updated_at, Utc.timestamp_opt(0, 0).unwrap());
}
