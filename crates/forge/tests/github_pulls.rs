#![allow(clippy::unwrap_used, clippy::expect_used)]

mod github_support;

use bauherr_forge::{ForgeError, ForgeRead, ForgeWrite, NewPullRequest, PullState};
use github_support::{json, serve, status};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

fn pull(extra: &Value) -> Value {
    let mut base = json!({
        "number": 7, "node_id": "PR_1", "html_url": "u", "title": "t", "body": "Fixes #3, closes #1", "state": "open",
        "head": {"ref": "bauherr/7", "sha": "h"}, "base": {"ref": "main"}, "user": {"login": "bot", "type": "Bot"},
        "created_at": "2026-10-29T09:00:00Z", "updated_at": "2026-10-29T10:00:00Z", "labels": [{"name": "l"}],
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

#[tokio::test]
async fn maps_a_pull_request_with_its_closing_issues_author_and_head() {
    let f = serve(|_, _, _| json(&pull(&json!({"draft": true})))).await;
    let got = f.github.get_pull_request("o/r", 7).await.unwrap();
    assert_eq!(got.state, PullState::Open);
    assert_eq!(
        (got.head.as_str(), got.base.as_str(), got.head_sha.as_str()),
        ("bauherr/7", "main", "h")
    );
    assert_eq!(got.closes, [1, 3]);
    assert!(got.draft && got.author_is_bot && !got.author_trusted);
    assert_eq!(got.labels, ["l"]);
    assert_eq!(got.mergeable, None);
    assert_eq!(got.merge_sha, None);
}

#[tokio::test]
async fn mergeable_is_false_for_false_and_dirty_true_for_true_and_unknown_for_null() {
    let cases = [
        (json!({"mergeable": false}), Some(false)),
        (
            json!({"mergeable": null, "mergeable_state": "dirty"}),
            Some(false),
        ),
        (
            json!({"mergeable": true, "mergeable_state": "clean"}),
            Some(true),
        ),
        (json!({"mergeable": null}), None),
    ];
    for (extra, expected) in cases {
        let f = serve(move |_, _, _| json(&pull(&extra))).await;
        assert_eq!(
            f.github.get_pull_request("o/r", 7).await.unwrap().mergeable,
            expected
        );
    }
}

#[tokio::test]
async fn a_merged_pull_request_carries_its_merge_commit_and_a_closed_one_does_not() {
    let merged = serve(|_, _, _| {
        json(&pull(&json!({"state": "closed", "merged_at": "2026-10-29T11:00:00Z", "merge_commit_sha": "m1", "closed_at": "2026-10-29T11:00:00Z"})))
    })
    .await;
    let got = merged.github.get_pull_request("o/r", 7).await.unwrap();
    assert_eq!(
        (got.state, got.merge_sha.as_deref()),
        (PullState::Merged, Some("m1"))
    );
    let closed =
        serve(|_, _, _| json(&pull(&json!({"state": "closed", "merge_commit_sha": "x"})))).await;
    let got = closed.github.get_pull_request("o/r", 7).await.unwrap();
    assert_eq!((got.state, got.merge_sha), (PullState::Closed, None));
}

#[tokio::test]
async fn lists_one_page_of_open_pull_requests_and_opens_one() {
    let f = serve(|method, _, _| {
        if method == "GET" {
            json(&json!([pull(&json!({}))]))
        } else {
            json(&pull(&json!({})))
        }
    })
    .await;
    assert_eq!(
        f.github
            .list_open_pull_requests("o/r", 2, 50)
            .await
            .unwrap()
            .len(),
        1
    );
    let opened = f
        .github
        .open_pull_request(
            "o/r",
            NewPullRequest {
                title: "t".into(),
                body: "b".into(),
                head: "h".into(),
                base: "main".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(opened.number, 7);
    let calls = f.calls().await;
    assert_eq!(
        calls[0].target,
        "/repos/o/r/pulls?state=open&sort=updated&direction=desc&per_page=50&page=2"
    );
    assert_eq!(
        calls[1].body,
        json!({"title": "t", "body": "b", "head": "h", "base": "main"})
    );
}

#[tokio::test]
async fn review_posts_one_comment_review_without_inline_comments() {
    let f = serve(|_, _, _| json(&json!({"id": 9, "user": {"login": "bot"}, "body": "sum", "submitted_at": "2026-10-29T10:00:00Z"}))).await;
    let comment = f.github.review_pull_request("o/r", 5, "sum").await.unwrap();
    assert_eq!(
        (
            comment.id.as_str(),
            comment.author.as_str(),
            comment.body.as_str()
        ),
        ("9", "bot", "sum")
    );
    assert_eq!(comment.created_at, comment.updated_at);
    let calls = f.calls().await;
    assert_eq!(calls[0].target, "/repos/o/r/pulls/5/reviews");
    assert_eq!(
        calls[0].body,
        json!({"event": "COMMENT", "body": "sum", "comments": []})
    );
}

#[tokio::test]
async fn retarget_patches_the_base() {
    let f = serve(|_, _, _| json(&json!({}))).await;
    f.github
        .retarget_pull_request("o/r", 8, "main")
        .await
        .unwrap();
    let calls = f.calls().await;
    assert_eq!(
        (calls[0].method.as_str(), calls[0].target.as_str()),
        ("PATCH", "/repos/o/r/pulls/8")
    );
    assert_eq!(calls[0].body, json!({"base": "main"}));
}

#[tokio::test]
async fn mark_ready_sends_the_node_id_to_the_graphql_mutation() {
    let f = serve(|method, _, _| {
        if method == "POST" {
            json(&json!({"data": {}}))
        } else {
            json(&pull(&json!({})))
        }
    })
    .await;
    f.github.mark_pull_request_ready("o/r", 7).await.unwrap();
    let calls = f.calls().await;
    assert_eq!(f.lines().await, ["GET /repos/o/r/pulls/7", "POST /graphql"]);
    assert!(
        calls[1].body["query"]
            .as_str()
            .unwrap()
            .contains("markPullRequestReadyForReview")
    );
    assert_eq!(calls[1].body["variables"], json!({"id": "PR_1"}));
}

#[tokio::test]
async fn graphql_errors_are_joined_into_the_message() {
    let f = serve(|method, _, _| {
        if method == "POST" {
            json(&json!({"errors": [{"message": "a"}, {"message": "b"}]}))
        } else {
            json(&pull(&json!({})))
        }
    })
    .await;
    let error = f
        .github
        .mark_pull_request_ready("o/r", 7)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Unexpected { message } if message == "GitHub GraphQL: a; b")
    );
}

#[tokio::test]
async fn merge_squashes_pinned_to_the_head_sha_and_returns_the_merge_commit() {
    let f = serve(|_, _, _| json(&json!({"sha": "m1", "merged": true}))).await;
    assert_eq!(
        f.github.merge_pull_request("o/r", 7, "h").await.unwrap(),
        "m1"
    );
    let calls = f.calls().await;
    assert_eq!(f.lines().await, ["PUT /repos/o/r/pulls/7/merge"]);
    assert_eq!(calls[0].body, json!({"merge_method": "squash", "sha": "h"}));
}

#[tokio::test]
async fn merge_refusals_405_409_422_become_merge_refused_and_are_not_retried() {
    for code in [405u16, 409, 422] {
        let f = serve(move |_, _, _| {
            ResponseTemplate::new(code).set_body_string("Head branch was modified")
        })
        .await;
        let error = f
            .github
            .merge_pull_request("o/r", 7, "h")
            .await
            .unwrap_err();
        assert!(
            matches!(&error, ForgeError::MergeRefused { reason, status: Some(s), .. } if *s == code && reason == "Head branch was modified"),
            "{error:?}"
        );
        assert_eq!(f.calls().await.len(), 1);
    }
    let broken = serve(|_, _, _| status(502)).await;
    let error = broken
        .github
        .merge_pull_request("o/r", 7, "h")
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        ForgeError::Transient {
            status: Some(502),
            ..
        }
    ));
    assert_eq!(broken.calls().await.len(), 1);
}

#[tokio::test]
async fn checks_list_runs_first_then_commit_statuses() {
    let f = serve(|_, target, _| {
        if target.contains("/status") {
            json(&json!({"statuses": [
                {"context": "ci/a", "state": "failure", "created_at": "2026-10-29T10:02:00Z"},
                {"context": "ci/b", "state": "pending", "created_at": "2026-10-29T10:03:00Z"},
                {"context": "ci/c", "state": "success", "created_at": "2026-10-29T10:04:00Z"},
                {"context": "ci/d", "state": "error", "created_at": "2026-10-29T10:05:00Z"},
            ]}))
        } else {
            json(&json!({"check_runs": [{
                "id": 1, "name": "build", "status": "completed", "conclusion": "success",
                "started_at": "2026-10-29T10:01:00Z", "html_url": "https://gh/run/1",
            }, {"name": "bare", "status": "queued", "conclusion": null}]}))
        }
    })
    .await;
    let checks = f.github.list_checks("o/r", "h").await.unwrap();
    let rows: Vec<_> = checks
        .iter()
        .map(|c| {
            (
                c.name.as_str(),
                c.status.as_str(),
                c.conclusion.as_deref(),
                c.url.as_deref(),
                c.started_at.is_some(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "build",
                "completed",
                Some("success"),
                Some("https://gh/run/1"),
                true
            ),
            ("bare", "queued", None, None, false),
            ("ci/a", "completed", Some("failure"), None, true),
            ("ci/b", "in_progress", None, None, true),
            ("ci/c", "completed", Some("success"), None, true),
            ("ci/d", "completed", Some("failure"), None, true),
        ]
    );
    assert_eq!(
        f.lines().await,
        [
            "GET /repos/o/r/commits/h/check-runs?filter=latest&per_page=100",
            "GET /repos/o/r/commits/h/status?per_page=100",
        ]
    );
}
