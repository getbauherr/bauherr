#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod gitlab_harness;

use bauherr_forge::{
    Branch, FileListing, ForgeError, ForgeRead, ForgeWrite, NewPullRequest, PullRequest, PullState,
    Repository,
};
use gitlab_harness::{P, Rig, at, fixture, json, on_day, status};
use serde_json::{Value, json};

fn missing() -> wiremock::ResponseTemplate {
    status(404, "{}")
}

#[tokio::test]
async fn files_are_listed_read_as_utf8_and_a_missing_one_is_not_found() {
    let rig = Rig::new(|_, path, _| {
        if path.contains("/repository/commits/") {
            json(json!({ "id": "c1" }))
        } else if path.contains("/repository/tree?") {
            json(json!([{ "type": "tree", "path": "d" }, { "type": "blob", "path": "d/a.md" }]))
        } else if path.contains("/missing.md?") {
            missing()
        } else if path.contains("/repository/files/") {
            json(json!({ "content": "aMOpbGxv", "blob_id": "b1" }))
        } else {
            json(fixture("projects")[0].clone())
        }
    })
    .await;
    assert_eq!(
        rig.gl.list_files("g/p", Some("main")).await.unwrap(),
        FileListing {
            commit: "c1".into(),
            paths: vec!["d/a.md".into()],
            truncated: false
        }
    );
    let paths = rig.paths().await;
    assert_eq!(paths[0].1, format!("{P}/repository/commits/main"));
    assert!(paths[1].1.contains("ref=c1&recursive=true&per_page=100"));
    assert_eq!(
        rig.gl
            .get_file("g/p", "d x/a.md", Some("c1"))
            .await
            .unwrap(),
        "héllo"
    );
    assert_eq!(
        rig.paths().await.last().unwrap().1,
        format!("{P}/repository/files/d%20x%2Fa.md?ref=c1")
    );
    let err = rig
        .gl
        .get_file("g/p", "missing.md", Some("c1"))
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::NotFound { .. }));
}

#[tokio::test]
async fn without_a_ref_the_default_branch_is_read_first() {
    let rig = Rig::new(|_, path, _| {
        if path == P {
            json(fixture("projects")[0].clone())
        } else if path.contains("/repository/commits/") {
            json(json!({ "id": "c1" }))
        } else if path.contains("/repository/tree?") {
            json(json!([]))
        } else {
            json(json!({ "content": "eA==" }))
        }
    })
    .await;
    rig.gl.list_files("g/p", None).await.unwrap();
    rig.gl.get_file("g/p", "a.md", None).await.unwrap();
    let paths = rig.paths().await;
    assert_eq!(paths[0].1, P);
    assert_eq!(paths[1].1, format!("{P}/repository/commits/main"));
    assert_eq!(paths[4].1, format!("{P}/repository/files/a.md?ref=main"));
}

#[tokio::test]
async fn repositories_and_branches_are_mapped() {
    let rig = Rig::new(|_, path, _| {
        if path.starts_with("/projects?") {
            json(fixture("projects"))
        } else if path.ends_with("/branches/none") {
            missing()
        } else if path.contains("/branches/") {
            json(json!({ "name": "main", "commit": { "id": "sha0" } }))
        } else {
            json(fixture("projects")[0].clone())
        }
    })
    .await;
    let repo = Repository {
        full_name: "g/p".into(),
        default_branch: "main".into(),
        url: "https://gitlab.test/g/p".into(),
    };
    assert_eq!(
        rig.gl.list_repositories().await.unwrap(),
        std::slice::from_ref(&repo)
    );
    assert_eq!(rig.gl.get_repository("g/p").await.unwrap(), repo);
    assert_eq!(
        rig.gl.get_branch("g/p", "main").await.unwrap(),
        Some(Branch {
            name: "main".into(),
            sha: "sha0".into()
        })
    );
    assert_eq!(rig.gl.get_branch("g/p", "none").await.unwrap(), None);
    assert!(rig.paths().await[0].1.contains("membership=true"));
}

fn open_request() -> NewPullRequest {
    NewPullRequest {
        title: "feat: x".into(),
        body: "Refs #7".into(),
        head: "bauherr/7-1".into(),
        base: "main".into(),
    }
}

#[tokio::test]
async fn open_pull_request_posts_and_maps_the_full_request() {
    let rig = Rig::new(|_, _, _| json(fixture("mr"))).await;
    let pr = rig
        .gl
        .open_pull_request("g/p", open_request())
        .await
        .unwrap();
    let calls = rig.calls().await;
    assert!(calls[0].is("POST", &format!("{P}/merge_requests")));
    assert_eq!(
        calls[0].body,
        Some(json!({
            "title": "feat: x",
            "description": "Refs #7",
            "source_branch": "bauherr/7-1",
            "target_branch": "main",
        }))
    );
    assert_eq!(calls.len(), 1);
    assert_eq!(
        pr,
        PullRequest {
            number: 196,
            url: "https://gitlab.test/g/p/-/merge_requests/196".into(),
            title: "feat: x".into(),
            body: "Refs #7".into(),
            state: PullState::Open,
            head: "bauherr/7-1".into(),
            base: "main".into(),
            head_sha: "abc123".into(),
            draft: true,
            author: String::new(),
            author_trusted: false,
            author_is_bot: false,
            created_at: at(8, 0, 0),
            updated_at: at(8, 30, 0),
            closed_at: None,
            labels: vec![],
            assignees: vec![],
            closes: vec![],
            mergeable: None,
            merge_sha: None,
        }
    );
}

#[tokio::test]
async fn states_and_merge_shas_come_from_the_request() {
    let rig = Rig::new(|_, path, _| match path.rsplit('/').next().unwrap() {
        "196" => json(fixture("mr_merged")),
        _ => json(fixture("mr_fork")),
    })
    .await;
    let merged = rig.gl.get_pull_request("g/p", 196).await.unwrap();
    assert_eq!(
        (merged.state, merged.merge_sha.as_deref()),
        (PullState::Merged, Some("def456"))
    );
    let fork = rig.gl.get_pull_request("g/p", 197).await.unwrap();
    assert_eq!(
        (fork.state, fork.merge_sha, fork.head.as_str()),
        (PullState::Closed, None, "bauherr/7-2")
    );
    assert!(!fork.draft);
}

#[tokio::test]
async fn a_merge_commit_wins_over_the_squash_commit_and_both_missing_fall_back_to_the_head() {
    let merged = |extra: Value| {
        let mut mr = fixture("mr_merged");
        for (k, v) in extra.as_object().unwrap() {
            mr[k] = v.clone();
        }
        mr
    };
    for (extra, want) in [
        (json!({ "merge_commit_sha": "m1" }), "m1"),
        (json!({ "squash_commit_sha": null }), "abc123"),
    ] {
        let mr = merged(extra);
        let rig = Rig::new(move |_, _, _| json(mr.clone())).await;
        assert_eq!(
            rig.gl
                .get_pull_request("g/p", 196)
                .await
                .unwrap()
                .merge_sha
                .as_deref(),
            Some(want)
        );
    }
}

#[tokio::test]
async fn mergeable_follows_has_conflicts_and_stays_unknown_while_checking() {
    let table = [
        (json!({ "has_conflicts": true }), Some(false)),
        (
            json!({ "has_conflicts": false, "detailed_merge_status": "mergeable" }),
            Some(true),
        ),
        (
            json!({ "has_conflicts": false, "detailed_merge_status": "checking" }),
            None,
        ),
        (json!({ "detailed_merge_status": "unchecked" }), None),
    ];
    for (extra, want) in table {
        let mut mr = fixture("mr");
        for (k, v) in extra.as_object().unwrap() {
            mr[k] = v.clone();
        }
        let rig = Rig::new(move |_, _, _| json(mr.clone())).await;
        assert_eq!(
            rig.gl.get_pull_request("g/p", 196).await.unwrap().mergeable,
            want,
            "{extra}"
        );
    }
}

#[tokio::test]
async fn the_open_list_is_one_page_latest_change_first_with_author_trust_and_closes() {
    let mr = json!({
        "iid": 3, "title": "m", "description": "Closes #4", "state": "opened", "draft": false,
        "source_branch": "h", "target_branch": "main", "sha": "s", "web_url": "u",
        "author": { "id": 7, "username": "jo" }, "labels": ["x"], "assignees": [{ "username": "a" }],
        "created_at": "2026-10-01T10:00:00.000Z", "updated_at": "2026-10-02T10:00:00.000Z",
    });
    let rig = Rig::new(move |_, path, _| {
        if path.contains("/members/all/7") {
            json(json!({ "access_level": 30 }))
        } else {
            json(json!([mr.clone()]))
        }
    })
    .await;
    let [p] = rig
        .gl
        .list_open_pull_requests("g/p", 3, 20)
        .await
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        (
            p.author.as_str(),
            p.author_trusted,
            p.updated_at,
            p.labels,
            p.assignees,
            p.closes
        ),
        (
            "jo",
            true,
            on_day(2, 10, 0, 0),
            vec!["x".to_owned()],
            vec!["a".to_owned()],
            vec![4]
        )
    );
    assert_eq!(
        rig.paths().await[0].1,
        format!("{P}/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=20&page=3")
    );
}

#[tokio::test]
async fn a_deleted_fork_with_a_null_source_project_is_no_error() {
    let mut fork = fixture("mr_fork");
    fork["source_project_id"] = Value::Null;
    let rig = Rig::new(move |_, _, _| json(json!([fork.clone()]))).await;
    let [p] = rig
        .gl
        .list_open_pull_requests("g/p", 1, 20)
        .await
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(p.number, 197);
}

#[tokio::test]
async fn review_pull_request_posts_one_note_on_the_request() {
    let rig = Rig::new(|_, _, _| json(json!({ "id": 1, "body": "sum", "author": { "username": "bot" }, "created_at": "2026-10-30T09:00:00.000Z" }))).await;
    let c = rig.gl.review_pull_request("g/p", 196, "sum").await.unwrap();
    assert_eq!(
        (c.author.as_str(), c.body.as_str(), c.id.as_str()),
        ("bot", "sum", "1")
    );
    let calls = rig.calls().await;
    assert!(calls[0].is("POST", &format!("{P}/merge_requests/196/notes")));
    assert_eq!(calls[0].body, Some(json!({ "body": "sum" })));
    assert_eq!(calls.len(), 1);
}

#[tokio::test]
async fn retarget_puts_the_target_branch() {
    let rig = Rig::new(|_, _, _| json(json!({}))).await;
    rig.gl
        .retarget_pull_request("g/p", 196, "main")
        .await
        .unwrap();
    let calls = rig.calls().await;
    assert!(calls[0].is("PUT", &format!("{P}/merge_requests/196")));
    assert_eq!(calls[0].body, Some(json!({ "target_branch": "main" })));
}

#[tokio::test]
async fn marking_ready_strips_the_draft_marker_and_writes_only_when_it_changed() {
    for (title, put) in [
        ("Draft: feat x", Some("feat x")),
        ("[DRAFT] feat x", Some("feat x")),
        ("feat x", None),
    ] {
        let rig = Rig::new(move |_, _, _| json(json!({ "title": title }))).await;
        rig.gl.mark_pull_request_ready("g/p", 196).await.unwrap();
        let calls = rig.calls().await;
        match put {
            Some(ready) => {
                assert!(calls[1].is("PUT", &format!("{P}/merge_requests/196")));
                assert_eq!(calls[1].body, Some(json!({ "title": ready })));
            }
            None => assert_eq!(calls.len(), 1, "{title}"),
        }
    }
}
