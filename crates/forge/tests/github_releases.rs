#![allow(clippy::unwrap_used, clippy::expect_used)]

mod github_support;

use std::collections::BTreeMap;

use bauherr_forge::{DeployStart, DeploymentState, ForgeError, ForgeRead, ForgeWrite, NewRelease};
use github_support::{json, serve, status};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

fn release(tag: &str, draft: bool) -> Value {
    json!({"id": 7, "tag_name": tag, "draft": draft, "name": tag, "body": "b", "html_url": "u", "created_at": "2026-10-29T10:00:00Z"})
}

fn new_release(sha: &str) -> NewRelease {
    NewRelease {
        tag: "v1.0.0".into(),
        sha: sha.into(),
        name: "v1.0.0".into(),
        body: "b".into(),
    }
}

#[tokio::test]
async fn list_releases_drops_drafts_and_releases_whose_tag_is_gone_without_asking_for_drafts() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/releases?per_page=30" => json(&json!([
            release("v1", false),
            release("v2", true),
            release("v3", false)
        ])),
        "/repos/o/r/commits/v1" => json(&json!({"sha": "a1"})),
        _ => status(404),
    })
    .await;
    let listed = f.github.list_releases("o/r").await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| (r.tag.as_str(), r.sha.as_str(), r.id.as_str()))
            .collect::<Vec<_>>(),
        [("v1", "a1", "7")]
    );
    assert!(
        !f.lines()
            .await
            .contains(&"GET /repos/o/r/commits/v2".to_owned())
    );
}

#[tokio::test]
async fn release_by_tag_asks_for_the_tag_and_its_commit_and_a_404_or_a_draft_gives_none() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/releases/tags/v1" => json(&release("v1", false)),
        "/repos/o/r/releases/tags/v2" => json(&release("v2", true)),
        "/repos/o/r/commits/v1" => json(&json!({"sha": "a1"})),
        _ => status(404),
    })
    .await;
    assert_eq!(
        f.github
            .release_by_tag("o/r", "v1")
            .await
            .unwrap()
            .unwrap()
            .sha,
        "a1"
    );
    assert_eq!(
        f.lines().await,
        [
            "GET /repos/o/r/releases/tags/v1",
            "GET /repos/o/r/commits/v1"
        ]
    );
    assert!(
        f.github
            .release_by_tag("o/r", "v9")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.github
            .release_by_tag("o/r", "v2")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(f.calls().await.len(), 4);
}

#[tokio::test]
async fn draft_release_creates_the_tag_and_a_draft_once() {
    let f = serve(|method, target, _| match (method, target) {
        ("POST", "/repos/o/r/git/refs") => ResponseTemplate::new(201).set_body_json(json!({})),
        ("POST", _) => json(&release("v1.0.0", true)),
        (_, "/repos/o/r/releases?per_page=100") => json(&json!([])),
        _ => json(&json!({"sha": "s1"})),
    })
    .await;
    let drafted = f
        .github
        .draft_release("o/r", new_release("s1"))
        .await
        .unwrap();
    assert!(drafted.draft);
    assert_eq!(drafted.sha, "s1");
    let posts: Vec<_> = f
        .calls()
        .await
        .into_iter()
        .filter(|c| c.method == "POST")
        .collect();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].target, "/repos/o/r/git/refs");
    assert_eq!(
        posts[0].body,
        json!({"ref": "refs/tags/v1.0.0", "sha": "s1"})
    );
    assert_eq!(posts[1].target, "/repos/o/r/releases");
    assert_eq!(
        posts[1].body,
        json!({"tag_name": "v1.0.0", "target_commitish": "s1", "name": "v1.0.0", "body": "b", "draft": true})
    );
}

#[tokio::test]
async fn draft_release_returns_the_known_release_of_the_tag_without_writing() {
    let f = serve(|_, target, _| match target {
        "/repos/o/r/releases?per_page=100" => json(&json!([release("v1.0.0", true)])),
        _ => json(&json!({"sha": "s1"})),
    })
    .await;
    let known = f
        .github
        .draft_release("o/r", new_release("s1"))
        .await
        .unwrap();
    assert_eq!((known.id.as_str(), known.draft), ("7", true));
    assert!(f.calls().await.iter().all(|c| c.method == "GET"));
}

#[tokio::test]
async fn a_tag_that_exists_on_an_older_commit_keeps_its_commit() {
    let f = serve(|method, target, _| match (method, target) {
        ("POST", "/repos/o/r/git/refs") => {
            ResponseTemplate::new(422).set_body_json(json!({"message": "exists"}))
        }
        ("POST", _) => json(&release("v1.0.0", true)),
        (_, "/repos/o/r/releases?per_page=100") => json(&json!([])),
        _ => json(&json!({"sha": "OLD"})),
    })
    .await;
    assert_eq!(
        f.github
            .draft_release("o/r", new_release("NEW"))
            .await
            .unwrap()
            .sha,
        "OLD"
    );
}

#[tokio::test]
async fn another_refusal_while_tagging_is_an_error() {
    let f = serve(|method, target, _| match (method, target) {
        ("POST", _) => status(403),
        _ => json(&json!([])),
    })
    .await;
    let error = f
        .github
        .draft_release("o/r", new_release("NEW"))
        .await
        .unwrap_err();
    assert!(matches!(error, ForgeError::Unauthorized { .. }));
}

#[tokio::test]
async fn publish_patches_the_draft_flag_and_reports_the_tag_commit() {
    let f = serve(|method, _, _| {
        if method == "PATCH" {
            json(&release("v1.0.0", false))
        } else {
            json(&json!({"sha": "s1"}))
        }
    })
    .await;
    let published = f.github.publish_release("o/r", "7", "notes").await.unwrap();
    assert_eq!((published.sha.as_str(), published.draft), ("s1", false));
    let calls = f.calls().await;
    assert_eq!(calls[0].target, "/repos/o/r/releases/7");
    assert_eq!(
        calls[0].body,
        json!({"draft": false, "body": "notes", "make_latest": "true"})
    );
}

#[tokio::test]
async fn publishing_a_release_whose_tag_is_gone_fails() {
    let f = serve(|method, _, _| {
        if method == "PATCH" {
            json(&release("v1.0.0", false))
        } else {
            status(404)
        }
    })
    .await;
    let error = f
        .github
        .publish_release("o/r", "7", "notes")
        .await
        .unwrap_err();
    assert!(matches!(error, ForgeError::Unexpected { .. }));
}

#[tokio::test]
async fn start_deploy_dispatches_the_workflow_file_at_the_ref_with_inputs() {
    let f = serve(|_, _, _| ResponseTemplate::new(204)).await;
    let inputs = BTreeMap::from([("version".to_owned(), "v1.0.0".to_owned())]);
    f.github
        .start_deploy(
            "o/r",
            DeployStart {
                workflow: ".github/workflows/production.yml".into(),
                git_ref: "v1.0.0".into(),
                inputs,
            },
        )
        .await
        .unwrap();
    let calls = f.calls().await;
    assert_eq!(
        calls[0].target,
        "/repos/o/r/actions/workflows/production.yml/dispatches"
    );
    assert_eq!(
        calls[0].body,
        json!({"ref": "v1.0.0", "inputs": {"version": "v1.0.0"}})
    );
}

#[tokio::test]
async fn latest_deployment_reads_the_address_of_the_newest_status() {
    let cases = [
        (
            json!([{"state": "success", "environment_url": "https://staging.example.com"}]),
            Some("https://staging.example.com"),
            DeploymentState::Success,
        ),
        (json!([{"state": "error"}]), None, DeploymentState::Failure),
        (
            json!([{"state": "failure"}]),
            None,
            DeploymentState::Failure,
        ),
        (
            json!([{"state": "in_progress"}]),
            None,
            DeploymentState::Pending,
        ),
        (json!([]), None, DeploymentState::Pending),
    ];
    for (statuses, url, state) in cases {
        let f = serve(move |_, target, _| {
            if target.contains("/statuses") {
                json(&statuses)
            } else {
                json(&json!([{"id": 7, "sha": "abc"}]))
            }
        })
        .await;
        let got = f
            .github
            .latest_deployment("o/r", "staging env")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (got.sha.as_str(), got.url.as_deref(), got.state),
            ("abc", url, state)
        );
        assert_eq!(
            f.lines().await,
            [
                "GET /repos/o/r/deployments?environment=staging%20env&per_page=1",
                "GET /repos/o/r/deployments/7/statuses?per_page=1",
            ]
        );
    }
}

#[tokio::test]
async fn no_deployment_is_none() {
    let f = serve(|_, _, _| json(&json!([]))).await;
    assert!(
        f.github
            .latest_deployment("o/r", "staging")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn the_commit_endpoint_refuses_addresses_that_are_not_public_https_without_a_request() {
    let f = serve(|_, _, _| json(&json!({}))).await;
    for url in [
        "http://staging.example.com",
        "https://localhost",
        "https://10.0.0.1",
        "https://intranet",
    ] {
        assert!(
            !f.github
                .commit_endpoint("o/r", url, "abcdef1234567")
                .await
                .unwrap()
        );
    }
    assert!(f.calls().await.is_empty());
}
