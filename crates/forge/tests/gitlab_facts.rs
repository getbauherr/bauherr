#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod gitlab_harness;

use std::collections::BTreeMap;

use bauherr_forge::{
    DeployStart, Deployment, DeploymentState, ForgeError, ForgeRead, ForgeWrite, NewRelease,
};
use chrono::{TimeZone, Utc};
use gitlab_harness::{P, Rig, json, status};
use serde_json::json;
use wiremock::ResponseTemplate;

#[tokio::test]
async fn branch_protection_is_yes_no_unknown_or_an_error() {
    for (code, want) in [
        (200, Some(true)),
        (404, Some(false)),
        (403, None),
        (401, None),
    ] {
        let rig = Rig::new(move |_, _, _| {
            if code == 200 {
                json(json!({ "name": "main" }))
            } else {
                status(code, "x")
            }
        })
        .await;
        assert_eq!(
            rig.gl.is_branch_protected("g/p", "main").await.unwrap(),
            want,
            "{code}"
        );
    }
    let broken = Rig::new(|_, _, _| status(500, "x")).await;
    broken
        .gl
        .is_branch_protected("g/p", "main")
        .await
        .unwrap_err();
}

#[tokio::test]
async fn an_existing_file_is_told_from_a_missing_one() {
    let rig = Rig::new(|_, path, _| {
        if path.contains("/repository/files/AGENTS.md?ref=main") {
            json(json!({}))
        } else {
            status(404, "{}")
        }
    })
    .await;
    assert!(
        rig.gl
            .file_exists("g/p", "AGENTS.md", "main")
            .await
            .unwrap()
    );
    assert!(
        !rig.gl
            .file_exists("g/p", "CLAUDE.md", "main")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn only_markdown_blobs_of_the_template_directory_count_as_issue_forms() {
    let rig = Rig::new(|_, path, _| {
        assert!(
            path.contains("path=.gitlab%2Fissue_templates&ref=main"),
            "{path}"
        );
        json(json!([
            { "type": "blob", "name": "bug.md" },
            { "type": "blob", "name": "x.yml" },
            { "type": "tree", "name": "s.md" },
        ]))
    })
    .await;
    assert_eq!(rig.gl.count_issue_forms("g/p", "main").await.unwrap(), 1);
    let none = Rig::new(|_, _, _| status(404, "{}")).await;
    assert_eq!(none.gl.count_issue_forms("g/p", "main").await.unwrap(), 0);
}

#[tokio::test]
async fn required_checks_are_always_empty_without_a_call() {
    let rig = Rig::new(|_, _, _| status(500, "x")).await;
    assert!(
        rig.gl
            .required_checks("g/p", "main")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(rig.calls().await.is_empty());
}

#[tokio::test]
async fn writing_needs_developer_access_on_the_project_or_its_group() {
    let level = |project: i64, group: i64| {
        let permissions = json!({
            "project_access": { "access_level": project },
            "group_access": { "access_level": group },
        });
        Rig::new(move |_, _, _| json(json!({ "permissions": permissions.clone() })))
    };
    assert!(level(0, 30).await.gl.can_write("g/p").await.unwrap());
    assert!(!level(20, 0).await.gl.can_write("g/p").await.unwrap());
    let none = Rig::new(|_, _, _| json(json!({ "permissions": { "project_access": null } }))).await;
    assert!(!none.gl.can_write("g/p").await.unwrap());
}

#[tokio::test]
async fn the_commit_date_is_read_from_committed_date() {
    let rig =
        Rig::new(|_, _, _| json(json!({ "committed_date": "2026-10-30T09:00:00.000+00:00" })))
            .await;
    let date = rig.gl.get_commit_date("g/p", "abc").await.unwrap();
    assert_eq!(date, Utc.with_ymd_and_hms(2026, 10, 30, 9, 0, 0).unwrap());
    assert_eq!(
        rig.paths().await[0].1,
        format!("{P}/repository/commits/abc")
    );
    let bad = Rig::new(|_, _, _| json(json!({}))).await;
    assert!(matches!(
        bad.gl.get_commit_date("g/p", "abc").await,
        Err(ForgeError::Unexpected { .. })
    ));
}

#[tokio::test]
async fn tags_are_listed_and_resolved() {
    let rig = Rig::new(|_, path, _| {
        if path.ends_with("/tags/v1.1.0-rc.1") {
            json(json!({ "name": "v1.1.0-rc.1", "commit": { "id": "c9" } }))
        } else if path.contains("/tags/") {
            status(404, "{}")
        } else {
            json(json!([{ "name": "v1.1.0-rc.1" }, { "name": "v1.0.0" }]))
        }
    })
    .await;
    assert_eq!(
        rig.gl.list_tags("g/p").await.unwrap(),
        ["v1.1.0-rc.1", "v1.0.0"]
    );
    assert_eq!(
        rig.gl
            .tag_sha("g/p", "v1.1.0-rc.1")
            .await
            .unwrap()
            .as_deref(),
        Some("c9")
    );
    assert_eq!(rig.gl.tag_sha("g/p", "v9.9.9").await.unwrap(), None);
    let paths = rig.paths().await;
    assert_eq!(paths[0].1, format!("{P}/repository/tags?per_page=100"));
    assert_eq!(paths[1].1, format!("{P}/repository/tags/v1.1.0-rc.1"));
}

#[tokio::test]
async fn releases_are_listed_from_one_page_of_30_and_found_by_tag() {
    let release = |tag: &str, sha: &str| {
        json!({ "tag_name": tag, "commit": { "id": sha }, "description": "b", "_links": { "self": "u" },
                "created_at": "2026-10-30T09:00:00.123Z" })
    };
    let rig = Rig::new(move |_, path, _| {
        if path.ends_with("/releases/v1.0.0") {
            json(release("v1.0.0", "c1"))
        } else if path.contains("/releases/") {
            status(404, "{}")
        } else {
            json(json!([
                release("v1.1.0-rc.1", "c9"),
                release("v1.0.0", "c1")
            ]))
        }
    })
    .await;
    let all = rig.gl.list_releases("g/p").await.unwrap();
    assert_eq!(
        all.iter()
            .map(|r| (r.id.as_str(), r.tag.as_str(), r.sha.as_str(), r.draft))
            .collect::<Vec<_>>(),
        [
            ("v1.1.0-rc.1", "v1.1.0-rc.1", "c9", false),
            ("v1.0.0", "v1.0.0", "c1", false)
        ]
    );
    assert_eq!(all[1].url, "u");
    assert_eq!(all[1].body, "b");
    assert_eq!(
        all[1].created_at,
        Some(
            Utc.with_ymd_and_hms(2026, 10, 30, 9, 0, 0).unwrap()
                + chrono::Duration::milliseconds(123)
        )
    );
    assert_eq!(rig.paths().await[0].1, format!("{P}/releases?per_page=30"));
    assert_eq!(
        rig.gl
            .release_by_tag("g/p", "v1.0.0")
            .await
            .unwrap()
            .unwrap()
            .sha,
        "c1"
    );
    assert_eq!(rig.gl.release_by_tag("g/p", "v9").await.unwrap(), None);
}

fn new_release(sha: &str) -> NewRelease {
    NewRelease {
        tag: "v1.0.0".into(),
        sha: sha.into(),
        name: "v1.0.0".into(),
        body: "b".into(),
    }
}

fn release_json(sha: &str) -> serde_json::Value {
    json!({ "tag_name": "v1.0.0", "name": "v1.0.0", "description": "b", "commit": { "id": sha }, "_links": { "self": "u" } })
}

#[tokio::test]
async fn a_draft_release_creates_the_tag_and_an_upcoming_release_then_publishes() {
    let rig = Rig::new(|method, path, _| {
        if method == "GET" && path.contains("/releases/") {
            status(404, "{}")
        } else {
            json(release_json("s1"))
        }
    })
    .await;
    let drafted = rig
        .gl
        .draft_release("g/p", new_release("s1"))
        .await
        .unwrap();
    assert!(drafted.draft);
    assert_eq!(drafted.id, "v1.0.0");
    let published = rig
        .gl
        .publish_release("g/p", "v1.0.0", "notes")
        .await
        .unwrap();
    assert!(!published.draft);
    let calls = rig.calls().await;
    let posts: Vec<&str> = calls
        .iter()
        .filter(|c| c.method == "POST")
        .map(|c| c.path.as_str())
        .collect();
    assert_eq!(
        posts,
        [format!("{P}/repository/tags"), format!("{P}/releases")]
    );
    assert_eq!(
        calls[1].body,
        Some(json!({ "tag_name": "v1.0.0", "ref": "s1" }))
    );
    assert_eq!(
        calls[2].body,
        Some(json!({
            "tag_name": "v1.0.0", "ref": "s1", "name": "v1.0.0", "description": "b",
            "released_at": "2027-12-22T00:00:00.000Z",
        }))
    );
    let put = calls.iter().find(|c| c.method == "PUT").unwrap();
    assert_eq!(put.path, format!("{P}/releases/v1.0.0"));
    assert_eq!(
        put.body,
        Some(json!({ "description": "notes", "released_at": "2026-12-22T00:00:00.000Z" }))
    );
}

#[tokio::test]
async fn a_draft_of_an_existing_tag_reports_where_the_tag_really_points() {
    let rig = Rig::new(|method, path, _| {
        if method == "GET" && path.contains("/releases/") {
            status(404, "{}")
        } else if path.ends_with("/repository/tags") {
            status(400, "Tag v1.0.0 already exists")
        } else {
            json(release_json("OLD"))
        }
    })
    .await;
    assert_eq!(
        rig.gl
            .draft_release("g/p", new_release("NEW"))
            .await
            .unwrap()
            .sha,
        "OLD"
    );
}

#[tokio::test]
async fn a_draft_of_a_known_release_returns_it_without_writing() {
    let rig = Rig::new(|_, _, _| json(release_json("OLD"))).await;
    assert_eq!(
        rig.gl
            .draft_release("g/p", new_release("NEW"))
            .await
            .unwrap()
            .sha,
        "OLD"
    );
    assert!(rig.calls().await.iter().all(|c| c.method == "GET"));
}

#[tokio::test]
async fn a_failing_tag_creation_other_than_already_exists_is_an_error() {
    let rig = Rig::new(|method, path, _| {
        if method == "GET" {
            status(404, "{}")
        } else if path.ends_with("/repository/tags") {
            status(403, "no")
        } else {
            json(release_json("s"))
        }
    })
    .await;
    let err = rig
        .gl
        .draft_release("g/p", new_release("s"))
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Unauthorized { .. }));
}

#[tokio::test]
async fn a_deploy_starts_a_pipeline_at_the_ref_with_the_inputs_as_variables() {
    let rig = Rig::new(|_, _, _| json(json!({}))).await;
    let inputs = BTreeMap::from([("version".to_owned(), "v1.0.0".to_owned())]);
    rig.gl
        .start_deploy(
            "g/p",
            DeployStart {
                workflow: ".gitlab-ci.yml".into(),
                git_ref: "v1.0.0".into(),
                inputs,
            },
        )
        .await
        .unwrap();
    let calls = rig.calls().await;
    assert!(calls[0].is("POST", &format!("{P}/pipeline")));
    assert_eq!(
        calls[0].body,
        Some(json!({ "ref": "v1.0.0", "variables": [{ "key": "version", "value": "v1.0.0" }] }))
    );
}

#[tokio::test]
async fn the_latest_deployment_reads_the_environment_address_and_maps_the_state() {
    let table = [
        ("success", DeploymentState::Success),
        ("failed", DeploymentState::Failure),
        ("canceled", DeploymentState::Failure),
        ("running", DeploymentState::Pending),
    ];
    for (status, state) in table {
        let rig = Rig::new(move |_, _, _| {
            json(json!([{
                "deployable": { "commit": { "id": "abc" } },
                "environment": { "external_url": "https://s.example.com" },
                "status": status,
            }]))
        })
        .await;
        assert_eq!(
            rig.gl.latest_deployment("g/p", "staging").await.unwrap(),
            Some(Deployment {
                sha: "abc".into(),
                url: Some("https://s.example.com".into()),
                state
            })
        );
    }
    let rig = Rig::new(|_, _, _| json(json!([{ "sha": "plain", "status": "success" }]))).await;
    assert_eq!(
        rig.gl.latest_deployment("g/p", "stag ing").await.unwrap(),
        Some(Deployment {
            sha: "plain".into(),
            url: None,
            state: DeploymentState::Success
        })
    );
    assert_eq!(
        rig.paths().await[0].1,
        format!("{P}/deployments?environment=stag%20ing&order_by=created_at&sort=desc&per_page=1")
    );
    let none = Rig::new(|_, _, _| json(json!([]))).await;
    assert_eq!(
        none.gl.latest_deployment("g/p", "staging").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_redirect_to_another_origin_is_not_followed_and_gets_no_token() {
    let target = Rig::new(|_, _, _| json(json!({ "username": "stolen" }))).await;
    let location = format!("{}/steal", target.server.uri());
    let rig = Rig::new(move |_, _, _| {
        ResponseTemplate::new(302).insert_header("location", location.as_str())
    })
    .await;
    assert!(rig.gl.whoami().await.is_err());
    assert!(target.calls().await.is_empty());
}

#[tokio::test]
async fn the_budget_is_kept_under_the_connection_key() {
    use bauherr_forge::http::Options;
    let options = Options {
        budget_key: Some("c1".into()),
        ..Options::default()
    };
    let rig = Rig::with_options("", options, |_, _, _| {
        json(json!({ "username": "bot" }))
            .insert_header("ratelimit-limit", "600")
            .insert_header("ratelimit-remaining", "599")
    })
    .await;
    assert!(rig.gl.budget().is_none());
    rig.gl.whoami().await.unwrap();
    let budget = rig.gl.budget().unwrap();
    assert_eq!((budget.limit, budget.remaining), (600, 599));
}
