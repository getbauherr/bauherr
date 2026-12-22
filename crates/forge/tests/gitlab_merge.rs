#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod gitlab_harness;

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bauherr_forge::{BranchMerge, Check, ForgeError, ForgeRead, ForgeWrite};
use gitlab_harness::{Call, P, Rig, fixture, json, status};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

fn summary(checks: &[Check]) -> Vec<(&str, &str, Option<&str>)> {
    checks
        .iter()
        .map(|c| (c.name.as_str(), c.status.as_str(), c.conclusion.as_deref()))
        .collect()
}

#[tokio::test]
async fn list_checks_maps_the_jobs_of_the_latest_pipeline() {
    let rig = Rig::new(|_, path, _| {
        if path.contains("/jobs") {
            json(fixture("jobs"))
        } else if path.contains("/bridges") {
            json(json!([]))
        } else {
            json(fixture("pipelines"))
        }
    })
    .await;
    let checks = rig.gl.list_checks("g/p", "abc123").await.unwrap();
    assert_eq!(
        summary(&checks),
        [
            ("test", "completed", Some("success")),
            ("lint", "completed", Some("failure")),
            ("optional", "completed", Some("neutral")),
            ("deploy", "completed", Some("skipped")),
            ("e2e", "in_progress", None),
            ("old", "completed", Some("cancelled")),
            ("skipme", "completed", Some("skipped")),
        ]
    );
    let paths: Vec<String> = rig.paths().await.into_iter().map(|(_, p)| p).collect();
    assert_eq!(
        paths,
        [
            format!("{P}/pipelines?sha=abc123&per_page=1"),
            format!("{P}/pipelines/2994845015/jobs?per_page=100"),
            format!("{P}/pipelines/2994845015/bridges?per_page=100"),
        ]
    );
}

#[tokio::test]
async fn no_pipeline_gives_no_checks() {
    let rig = Rig::new(|_, _, _| json(json!([]))).await;
    assert!(rig.gl.list_checks("g/p", "none").await.unwrap().is_empty());
    assert_eq!(rig.calls().await.len(), 1);
}

#[tokio::test]
async fn the_pipeline_itself_is_a_check_when_its_jobs_do_not_tell() {
    let run = |status: &'static str, bridges: Value| async move {
        let rig = Rig::new(move |_, path, _| {
            if path.contains("/jobs") {
                json(json!([]))
            } else if path.contains("/bridges") {
                json(bridges.clone())
            } else {
                json(json!([{ "id": 5, "status": status }]))
            }
        })
        .await;
        rig.gl.list_checks("g/p", "s").await.unwrap()
    };
    let failed = run("failed", json!([])).await;
    assert_eq!(
        summary(&failed),
        [("pipeline", "completed", Some("failure"))]
    );
    let canceled = run("canceled", json!([])).await;
    assert_eq!(
        summary(&canceled),
        [("pipeline", "completed", Some("cancelled"))]
    );
    let running = run("running", json!([])).await;
    assert_eq!(summary(&running), [("pipeline", "in_progress", None)]);
    assert!(run("success", json!([])).await.is_empty());
    let bridged = run(
        "failed",
        json!([{ "id": 9, "name": "child", "status": "failed" }]),
    )
    .await;
    assert_eq!(summary(&bridged), [("child", "completed", Some("failure"))]);
}

fn merging_rig() -> (
    Arc<AtomicBool>,
    impl Fn(&str, &str, Option<Value>) -> ResponseTemplate,
) {
    let merged = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&merged);
    let handler = move |method: &str, path: &str, _: Option<Value>| {
        if method == "PUT" {
            seen.store(true, Ordering::SeqCst);
        }
        if path == P {
            json(json!({ "squash_option": "default_on" }))
        } else if method == "PUT" {
            json(json!({}))
        } else if seen.load(Ordering::SeqCst) {
            json(fixture("mr_merged"))
        } else {
            json(fixture("mr"))
        }
    };
    (merged, handler)
}

#[tokio::test]
async fn merge_squashes_pinned_to_the_expected_head_and_returns_the_squash_sha() {
    let (_, handler) = merging_rig();
    let rig = Rig::new(handler).await;
    let sha = rig
        .gl
        .merge_pull_request("g/p", 196, "abc123")
        .await
        .unwrap();
    assert_eq!(sha, "def456");
    let calls = rig.calls().await;
    let shape: Vec<(&str, &str)> = calls
        .iter()
        .map(|c| (c.method.as_str(), c.path.as_str()))
        .collect();
    assert_eq!(
        shape,
        [
            ("GET", format!("{P}/merge_requests/196").as_str()),
            ("GET", P),
            ("PUT", format!("{P}/merge_requests/196/merge").as_str()),
            ("GET", format!("{P}/merge_requests/196").as_str()),
        ]
    );
    assert_eq!(
        calls[2].body,
        Some(json!({ "squash": true, "sha": "abc123" }))
    );
    assert!(rig.sleeps().is_empty());
}

#[tokio::test]
async fn a_moved_head_and_an_unmergeable_request_are_merge_refusals() {
    for code in [409u16, 405, 422] {
        let rig = Rig::new(move |method, path, _| {
            if method == "PUT" {
                status(code, "nope")
            } else if path == P {
                json(json!({}))
            } else {
                json(fixture("mr"))
            }
        })
        .await;
        let err = rig
            .gl
            .merge_pull_request("g/p", 196, "old")
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ForgeError::MergeRefused { status: Some(s), reason, .. } if *s == code && reason == "nope"),
            "{code}: {err:?}"
        );
    }
}

#[tokio::test]
async fn an_unauthorized_merge_stays_an_unauthorized_error() {
    let rig = Rig::new(|method, path, _| {
        if method == "PUT" {
            status(403, "no")
        } else if path == P {
            json(json!({}))
        } else {
            json(fixture("mr"))
        }
    })
    .await;
    let err = rig.gl.merge_pull_request("g/p", 196, "").await.unwrap_err();
    assert!(matches!(err, ForgeError::Unauthorized { status: 403, .. }));
}

#[tokio::test]
async fn an_asynchronous_merge_is_polled_through_the_delays() {
    let gets = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&gets);
    let rig = Rig::new(move |method, path, _| {
        if path == P || method != "GET" {
            return json(json!({}));
        }
        if seen.fetch_add(1, Ordering::SeqCst) + 1 > 4 {
            json(fixture("mr_merged"))
        } else {
            json(fixture("mr"))
        }
    })
    .await;
    assert_eq!(
        rig.gl.merge_pull_request("g/p", 196, "").await.unwrap(),
        "def456"
    );
    assert_eq!(rig.sleeps(), [500, 1000, 2000]);
}

#[tokio::test]
async fn a_fast_forward_merge_without_merge_or_squash_sha_falls_back_to_the_head() {
    let mut ff = fixture("mr_merged");
    ff["squash_commit_sha"] = Value::Null;
    ff["merge_commit_sha"] = Value::Null;
    let rig = Rig::new(move |_, _, _| json(ff.clone())).await;
    assert_eq!(
        rig.gl.merge_pull_request("g/p", 196, "").await.unwrap(),
        "abc123"
    );
}

#[tokio::test]
async fn a_merge_that_never_completes_is_pending_and_an_already_merged_one_is_not_put_again() {
    let rig = Rig::new(|_, path, _| {
        if path == P {
            json(json!({}))
        } else {
            json(fixture("mr"))
        }
    })
    .await;
    let err = rig.gl.merge_pull_request("g/p", 196, "").await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::MergePending { message } if message == "GitLab accepted the merge of !196 but it is not merged yet")
    );
    assert_eq!(rig.sleeps(), [500, 1000, 2000, 4000, 8000, 15000]);
    assert!(rig.calls().await.iter().any(|c| c.method == "PUT"));

    let done = Rig::new(|_, _, _| json(fixture("mr_merged"))).await;
    assert_eq!(
        done.gl.merge_pull_request("g/p", 196, "").await.unwrap(),
        "def456"
    );
    assert!(done.calls().await.iter().all(|c| c.method == "GET"));
}

#[tokio::test]
async fn a_request_closed_instead_of_merged_left_no_merge_sha() {
    let rig = Rig::new(|_, path, _| {
        if path == P {
            json(json!({}))
        } else {
            json(fixture("mr_fork"))
        }
    })
    .await;
    let err = rig.gl.merge_pull_request("g/p", 197, "").await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::Unexpected { message } if message.contains("left no merge sha (state closed)"))
    );
}

#[tokio::test]
async fn the_project_squash_option_never_sends_no_squash_and_an_empty_sha_is_left_out() {
    let (_, merging) = merging_rig();
    let rig = Rig::new(move |method, path, body| {
        if path == P {
            json(json!({ "squash_option": "never" }))
        } else {
            merging(method, path, body)
        }
    })
    .await;
    rig.gl.merge_pull_request("g/p", 196, "").await.unwrap();
    let put = rig
        .calls()
        .await
        .into_iter()
        .find(|c| c.method == "PUT")
        .unwrap();
    assert_eq!(put.body, Some(json!({ "squash": false })));
}

const HEAD: &str = "abcdef1234567890";

fn train_mr(extra: &Value) -> Value {
    let mut mr = fixture("mr");
    mr["iid"] = json!(300);
    mr["state"] = json!("opened");
    mr["draft"] = json!(false);
    mr["source_branch"] = json!("bauherr/train-merge-abcdef123456");
    mr["target_branch"] = json!("bauherr/train");
    for (k, v) in extra.as_object().unwrap() {
        mr[k] = v.clone();
    }
    mr
}

fn train(statuses: Vec<Value>, merge: fn() -> ResponseTemplate) -> impl Future<Output = Rig> {
    let polls = AtomicUsize::new(0);
    Rig::new(move |method, path, _| {
        let is = |m: &str, tail: &str| method == m && path.ends_with(tail);
        if is("GET", "/repository/branches/bauherr%2Ftrain") {
            json(json!({ "name": "bauherr/train", "commit": { "id": "tip" } }))
        } else if path.contains("/repository/commits/") {
            json(json!({ "id": HEAD }))
        } else if path.contains("/repository/merge_base") {
            json(json!({ "id": "older" }))
        } else if is("POST", "/merge_requests") {
            json(train_mr(&json!({})))
        } else if is("PUT", "/merge") {
            merge()
        } else if is("GET", "/merge_requests/300") {
            let at = polls.fetch_add(1, Ordering::SeqCst).min(statuses.len() - 1);
            json(train_mr(&statuses[at]))
        } else if method == "DELETE" {
            status(404, "{}")
        } else {
            json(train_mr(&json!({})))
        }
    })
}

fn ok() -> ResponseTemplate {
    json(json!({}))
}

fn cleaned_up(calls: &[Call]) {
    assert!(
        calls
            .iter()
            .any(|c| c.is("PUT", &format!("{P}/merge_requests/300"))
                && c.body.as_ref().is_some_and(|b| b["state_event"] == "close"))
    );
    assert!(calls.iter().filter(|c| c.method == "DELETE").count() >= 2);
}

#[tokio::test]
async fn a_contained_head_needs_no_merge() {
    let rig = Rig::new(|_, path, _| {
        if path.contains("/repository/branches/") {
            json(json!({ "commit": { "id": "tip" } }))
        } else if path.contains("/repository/merge_base")
            || path.ends_with(&format!("/repository/commits/{HEAD}"))
        {
            json(json!({ "id": HEAD }))
        } else {
            json(json!({ "id": "tip" }))
        }
    })
    .await;
    assert_eq!(
        rig.gl
            .merge_into_branch("g/p", "bauherr/train", HEAD)
            .await
            .unwrap(),
        BranchMerge::Merged { sha: "tip".into() }
    );
    let paths = rig.paths().await;
    assert!(paths.iter().all(|(m, _)| m == "GET"));
    assert!(
        paths
            .iter()
            .any(|(_, p)| p == &format!("{P}/repository/commits/{HEAD}"))
    );
    assert!(
        paths
            .iter()
            .any(|(_, p)| p == &format!("{P}/repository/merge_base?refs[]={HEAD}&refs[]=tip"))
    );
}

#[tokio::test]
async fn a_missing_target_branch_is_not_found() {
    let rig = Rig::new(|_, _, _| status(404, "{}")).await;
    let err = rig
        .gl
        .merge_into_branch("g/p", "gone", HEAD)
        .await
        .unwrap_err();
    assert!(matches!(&err, ForgeError::NotFound { message } if message == "no branch gone"));
}

#[tokio::test]
async fn merge_into_branch_merges_a_temporary_request_without_squash() {
    let rig = train(
        vec![json!({ "state": "merged", "merge_commit_sha": "m1" })],
        ok,
    )
    .await;
    assert_eq!(
        rig.gl
            .merge_into_branch("g/p", "bauherr/train", HEAD)
            .await
            .unwrap(),
        BranchMerge::Merged { sha: "m1".into() }
    );
    let calls = rig.calls().await;
    let post = calls
        .iter()
        .find(|c| c.is("POST", &format!("{P}/merge_requests")))
        .unwrap();
    let body = post.body.clone().unwrap();
    assert_eq!(body["target_branch"], "bauherr/train");
    assert_eq!(body["source_branch"], "bauherr/train-merge-abcdef123456");
    assert_eq!(
        body["title"],
        "bauherr train: merge abcdef1 into bauherr/train"
    );
    let merge = calls
        .iter()
        .find(|c| c.method == "PUT" && c.path.ends_with("/merge"))
        .unwrap();
    assert_eq!(
        merge.body,
        Some(json!({ "squash": false, "should_remove_source_branch": true, "sha": HEAD }))
    );
    let branch_create = calls
        .iter()
        .find(|c| c.method == "POST" && c.path.contains("/repository/branches?"))
        .unwrap();
    assert!(
        branch_create
            .path
            .ends_with("?branch=bauherr%2Ftrain-merge-abcdef123456&ref=abcdef1234567890")
    );
}

#[tokio::test]
async fn the_merge_waits_while_the_status_is_checking() {
    let rig = train(
        vec![
            json!({ "detailed_merge_status": "checking" }),
            json!({ "detailed_merge_status": "mergeable" }),
            json!({ "state": "merged", "detailed_merge_status": "not_open", "merge_commit_sha": "m1" }),
        ],
        ok,
    )
    .await;
    assert_eq!(
        rig.gl
            .merge_into_branch("g/p", "bauherr/train", HEAD)
            .await
            .unwrap(),
        BranchMerge::Merged { sha: "m1".into() }
    );
    assert_eq!(rig.sleeps(), [500]);
    assert!(
        rig.calls()
            .await
            .iter()
            .any(|c| c.method == "PUT" && c.path.ends_with("/merge"))
    );
}

#[tokio::test]
async fn real_conflicts_are_reported_without_merging_and_the_temporary_request_is_cleaned_up() {
    for status in [
        json!({ "has_conflicts": true, "merge_status": "cannot_be_merged" }),
        json!({ "detailed_merge_status": "conflict" }),
    ] {
        let rig = train(vec![status], ok).await;
        assert_eq!(
            rig.gl
                .merge_into_branch("g/p", "bauherr/train", HEAD)
                .await
                .unwrap(),
            BranchMerge::Conflict
        );
        let calls = rig.calls().await;
        assert!(
            !calls
                .iter()
                .any(|c| c.method == "PUT" && c.path.ends_with("/merge"))
        );
        cleaned_up(&calls);
    }
}

#[tokio::test]
async fn a_refusal_without_a_conflict_names_the_status_and_the_settings_and_cleans_up() {
    let rig = train(
        vec![json!({ "detailed_merge_status": "ci_must_pass" })],
        || status(405, "pipeline must succeed"),
    )
    .await;
    let err = rig
        .gl
        .merge_into_branch("g/p", "bauherr/train", HEAD)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 405, message }
            if message.contains("ci_must_pass") && message.contains("merge settings")
                && message.starts_with("GitLab PUT merge_requests/300/merge -> 405: ")),
        "{err:?}"
    );
    cleaned_up(&rig.calls().await);
}

#[tokio::test]
async fn a_status_that_never_settles_is_pending_and_cleaned_up() {
    let rig = train(vec![json!({ "detailed_merge_status": "checking" })], ok).await;
    let err = rig
        .gl
        .merge_into_branch("g/p", "bauherr/train", HEAD)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::MergePending { .. }));
    assert_eq!(rig.sleeps(), [500, 1000, 2000, 4000]);
    cleaned_up(&rig.calls().await);
}

#[tokio::test]
async fn an_accepted_but_unfinished_train_merge_is_pending_and_leaves_the_temporary_request() {
    let rig = train(vec![json!({ "detailed_merge_status": "mergeable" })], ok).await;
    let err = rig
        .gl
        .merge_into_branch("g/p", "bauherr/train", HEAD)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::MergePending { message } if message.contains("accepted the train merge of !300"))
    );
    assert!(
        !rig.calls()
            .await
            .iter()
            .any(|c| c.method == "PUT"
                && c.body.as_ref().is_some_and(|b| b["state_event"] == "close"))
    );
}
