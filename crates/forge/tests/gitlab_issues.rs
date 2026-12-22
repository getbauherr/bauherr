#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod gitlab_harness;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bauherr_forge::http::Options;
use bauherr_forge::{
    CloseReason, ForgeError, ForgeRead, ForgeWrite, Issue, IssueRef, IssueState, NewIssue,
};
use chrono::{TimeZone, Utc};
use gitlab_harness::{P, Rig, at, fixture, json, status};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

fn query(path: &str) -> HashMap<String, String> {
    let url = url_of(path);
    url.query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn url_of(path: &str) -> reqwest::Url {
    reqwest::Url::parse(&format!("https://x{path}")).unwrap()
}

#[tokio::test]
async fn get_issue_maps_the_issue_its_relations_and_close_reason() {
    let rig = Rig::new(move |_, _, _| json(fixture("issue"))).await;
    let issue = rig.gl.get_issue("g/p", 7).await.unwrap();
    let calls = rig.calls().await;
    assert_eq!(calls.len(), 1);
    assert!(calls[0].is("GET", &format!("{P}/issues/7")));
    assert_eq!(calls[0].token.as_deref(), Some("tok"));
    assert_eq!(
        issue,
        Issue {
            number: 7,
            url: "https://gitlab.test/g/p/-/issues/7".into(),
            title: "Dark theme".into(),
            body: "Body text".into(),
            state: IssueState::Closed,
            labels: vec![
                "bauherr:stage:build".into(),
                "bauherr:close-reason:not_planned".into()
            ],
            assignees: vec!["bauherr-bot".into(), "sebastian".into()],
            author: "carol".into(),
            author_trusted: false,
            author_is_bot: false,
            created_at: at(8, 0, 0),
            updated_at: at(10, 0, 0),
            closed_at: None,
            close_reason: Some(CloseReason::NotPlanned),
            parent: Some(1),
            blocked_by: vec![3],
        }
    );
}

#[tokio::test]
async fn a_closed_issue_without_a_reason_label_reads_completed_and_an_open_one_has_none() {
    let closed =
        Rig::new(move |_, _, _| json(json!({ "iid": 1, "state": "closed", "labels": [] }))).await;
    assert_eq!(
        closed.gl.get_issue("g/p", 1).await.unwrap().close_reason,
        Some(CloseReason::Completed)
    );
    let open = Rig::new(move |_, _, _| json(json!({ "iid": 1, "state": "opened" }))).await;
    assert_eq!(
        open.gl.get_issue("g/p", 1).await.unwrap().close_reason,
        None
    );
}

#[tokio::test]
async fn list_open_issues_asks_for_opened_and_follows_the_next_link() {
    let api = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&api);
    let rig = Rig::new(move |_, path, _| {
        if path.contains("page=2") {
            json(fixture("issues_page2"))
        } else {
            let next = format!("<{}{P}/issues?page=2>; rel=\"next\"", seen.lock().unwrap());
            json(fixture("issues_page1")).insert_header("link", next.as_str())
        }
    })
    .await;
    *api.lock().unwrap() = rig.api();
    let refs = rig.gl.list_open_issues("g/p").await.unwrap();
    assert_eq!(refs.iter().map(|r| r.number).collect::<Vec<_>>(), [1, 2, 3]);
    let calls = rig.calls().await;
    assert_eq!(
        calls[0].path,
        format!("{P}/issues?state=opened&per_page=100")
    );
    assert_eq!(calls.len(), 2);
}

#[tokio::test]
async fn poll_sends_updated_after_only_with_a_cursor_in_milliseconds() {
    let rig = Rig::new(move |_, _, _| json(fixture("issues_page1"))).await;
    let first = rig.gl.poll_issues("g/p", None).await.unwrap();
    let again = rig.gl.poll_issues("g/p", Some(at(9, 0, 0))).await.unwrap();
    let calls = rig.calls().await;
    let q0 = query(&calls[0].path);
    assert!(!q0.contains_key("updated_after"));
    assert_eq!(
        ["state", "order_by", "sort", "per_page"].map(|k| q0[k].as_str()),
        ["all", "updated_at", "asc", "100"]
    );
    assert_eq!(
        query(&calls[1].path)["updated_after"],
        "2026-10-30T09:00:00.000Z"
    );
    assert!(
        calls[1]
            .path
            .contains("updated_after=2026-10-30T09%3A00%3A00.000Z")
    );
    assert_eq!(
        first,
        [
            IssueRef {
                number: 1,
                updated_at: at(9, 0, 0)
            },
            IssueRef {
                number: 2,
                updated_at: at(9, 30, 0)
            },
        ]
    );
    assert_eq!(again.len(), 2);
}

#[tokio::test]
async fn create_issue_posts_then_reads_the_issue_back() {
    let rig = Rig::new(move |method, _, _| {
        json(if method == "POST" {
            json!({ "iid": 7 })
        } else {
            fixture("issue")
        })
    })
    .await;
    let issue = rig
        .gl
        .create_issue(
            "g/p",
            NewIssue {
                title: "T".into(),
                body: "B".into(),
                labels: vec!["a".into(), "b".into()],
            },
        )
        .await
        .unwrap();
    assert_eq!(issue.number, 7);
    let calls = rig.calls().await;
    assert!(calls[0].is("POST", &format!("{P}/issues")));
    assert_eq!(
        calls[0].body,
        Some(json!({ "title": "T", "description": "B", "labels": "a,b" }))
    );
    assert!(calls[1].is("GET", &format!("{P}/issues/7")));
    assert_eq!(calls.len(), 2);
}

#[tokio::test]
async fn comments_drop_system_notes_filter_by_update_time_and_write_in_the_right_shape() {
    let rig = Rig::new(move |method, _, _| {
        if method == "GET" {
            json(fixture("notes"))
        } else {
            json(json!({ "id": 12, "body": "x", "author": { "username": "bauherr-bot" }, "created_at": "2026-10-30T09:10:00.000Z" }))
        }
    })
    .await;
    let all = rig.gl.list_issue_comments("g/p", 7, None).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|c| (c.id.as_str(), c.author.as_str(), c.created_at))
            .collect::<Vec<_>>(),
        [
            ("12", "bauherr-bot", at(9, 10, 0)),
            ("13", "sebastian", at(9, 20, 0))
        ]
    );
    assert_eq!(all[1].updated_at, at(9, 50, 0));
    let since = rig
        .gl
        .list_issue_comments("g/p", 7, Some(at(9, 40, 0)))
        .await
        .unwrap();
    assert_eq!(
        since.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["13"]
    );

    let made = rig.gl.comment_on_issue("g/p", 7, "hi").await.unwrap();
    assert_eq!(made.updated_at, at(9, 10, 0));
    rig.gl
        .update_issue_comment("g/p", 7, "12", "edit")
        .await
        .unwrap();
    let calls = rig.calls().await;
    assert_eq!(
        calls[0].path,
        format!("{P}/issues/7/notes?sort=asc&order_by=created_at&per_page=100")
    );
    assert!(calls[2].is("POST", &format!("{P}/issues/7/notes")));
    assert_eq!(calls[2].body, Some(json!({ "body": "hi" })));
    assert!(calls[3].is("PUT", &format!("{P}/issues/7/notes/12")));
    assert_eq!(calls[3].body, Some(json!({ "body": "edit" })));
}

#[tokio::test]
async fn labels_are_added_and_removed_comma_joined() {
    let rig = Rig::new(move |_, _, _| json(fixture("issue"))).await;
    rig.gl
        .add_labels("g/p", 7, &["a".into(), "b".into()])
        .await
        .unwrap();
    rig.gl
        .remove_labels("g/p", 7, &["gone".into(), "c".into()])
        .await
        .unwrap();
    let calls = rig.calls().await;
    assert!(calls[0].is("PUT", &format!("{P}/issues/7")));
    assert_eq!(calls[0].body, Some(json!({ "add_labels": "a,b" })));
    assert_eq!(calls[1].body, Some(json!({ "remove_labels": "gone,c" })));
}

#[tokio::test]
async fn close_adds_the_reason_label_and_reopen_drops_it_for_a_closed_issue_only() {
    let rig = Rig::new(move |method, _, _| {
        json(if method == "GET" {
            fixture("issue")
        } else {
            json!({})
        })
    })
    .await;
    rig.gl
        .close_issue("g/p", 7, CloseReason::Duplicate)
        .await
        .unwrap();
    rig.gl.reopen_issue("g/p", 7).await.unwrap();
    let calls = rig.calls().await;
    assert_eq!(
        calls[0].body,
        Some(json!({ "state_event": "close", "add_labels": "bauherr:close-reason:duplicate" }))
    );
    assert_eq!(
        calls[2].body,
        Some(json!({
            "state_event": "reopen",
            "remove_labels": "bauherr:close-reason:completed,bauherr:close-reason:not_planned,bauherr:close-reason:duplicate",
        }))
    );

    let opened = Rig::new(move |method, _, _| {
        json(if method == "GET" {
            json!({ "state": "opened" })
        } else {
            json!({})
        })
    })
    .await;
    opened.gl.reopen_issue("g/p", 7).await.unwrap();
    let body = opened.calls().await[1].body.clone().unwrap();
    assert!(body.get("state_event").is_none());
}

#[tokio::test]
async fn relations_live_in_the_description() {
    let issues = Arc::new(Mutex::new(HashMap::from([
        (1, "parent".to_owned()),
        (2, "child".to_owned()),
        (3, "blocker".to_owned()),
    ])));
    let store = Arc::clone(&issues);
    let rig = Rig::new(move |method, path, body| {
        let id: i64 = path.rsplit('/').next().unwrap().parse().unwrap();
        let mut issues = store.lock().unwrap();
        if method == "PUT" {
            let description = body.unwrap()["description"].as_str().unwrap().to_owned();
            issues.insert(id, description);
        }
        json(json!({ "iid": id, "state": "opened", "description": issues[&id] }))
    })
    .await;
    rig.gl.add_sub_issue("g/p", 1, 2).await.unwrap();
    rig.gl.add_blocked_by("g/p", 2, 3).await.unwrap();
    let rendered = "child\n\n<!-- bauherr:relations -->\nParent: #1\nBlocked by: #3\n<!-- /bauherr:relations -->";
    assert_eq!(issues.lock().unwrap()[&2], rendered);

    let child = rig.gl.get_issue("g/p", 2).await.unwrap();
    assert_eq!(
        (child.body.as_str(), child.parent, child.blocked_by.clone()),
        ("child", Some(1), vec![3])
    );

    let one_parent = rig.gl.add_sub_issue("g/p", 1, 2).await.unwrap_err();
    assert!(
        matches!(&one_parent, ForgeError::Rejected { status: 422, message } if message.contains("one parent"))
    );
    let blocked = rig.gl.add_blocked_by("g/p", 2, 3).await.unwrap_err();
    assert!(
        matches!(&blocked, ForgeError::Rejected { status: 422, message } if message == "already blocked")
    );
    assert!(
        rig.calls()
            .await
            .iter()
            .all(|c| c.path.starts_with(&format!("{P}/issues/")))
    );

    rig.gl.remove_sub_issue("g/p", 9, 2).await.unwrap();
    assert_eq!(issues.lock().unwrap()[&2], rendered);
    rig.gl.remove_sub_issue("g/p", 1, 2).await.unwrap();
    rig.gl.remove_blocked_by("g/p", 2, 3).await.unwrap();
    assert_eq!(issues.lock().unwrap()[&2], "child");
}

#[tokio::test]
async fn a_missing_parent_issue_is_not_found_and_nothing_is_written() {
    let rig = Rig::new(move |_, path, _| {
        if path.ends_with("/issues/1") {
            status(404, "{}")
        } else {
            json(json!({ "iid": 2, "description": "child" }))
        }
    })
    .await;
    let err = rig.gl.add_sub_issue("g/p", 1, 2).await.unwrap_err();
    assert!(matches!(err, ForgeError::NotFound { .. }));
    assert!(rig.calls().await.iter().all(|c| c.method == "GET"));
}

#[tokio::test]
async fn whoami_and_user_exists_read_the_user_endpoints() {
    let rig = Rig::new(move |_, path, _| match path {
        "/user" => json(json!({ "username": "bauherr-bot" })),
        "/users?username=ghost" => json(json!([])),
        _ => json(fixture("users")),
    })
    .await;
    assert_eq!(
        rig.gl.whoami().await.unwrap().as_deref(),
        Some("bauherr-bot")
    );
    assert!(rig.gl.user_exists("bauherr-bot").await.unwrap());
    assert!(!rig.gl.user_exists("ghost").await.unwrap());
}

#[tokio::test]
async fn an_author_is_trusted_from_reporter_access_and_asked_once() {
    let issue = json!({
        "iid": 1, "state": "opened", "created_at": "2026-10-01T10:00:00.000Z",
        "updated_at": "2026-10-02T10:00:00.000Z", "closed_at": "2026-10-03T10:00:00.000Z",
        "author": { "id": 7, "username": "jo" },
    });
    let levels = |levels: HashMap<i64, i64>| {
        let issue = issue.clone();
        move |_: &str, path: &str, _: Option<Value>| {
            if let Some(id) = path.split("/members/all/").nth(1) {
                return match levels.get(&id.parse().unwrap()) {
                    Some(level) => json(json!({ "access_level": level })),
                    None => status(404, "no"),
                };
            }
            json(issue.clone())
        }
    };
    let reporter = Rig::new(levels(HashMap::from([(7, 20)]))).await;
    let first = reporter.gl.get_issue("g/p", 1).await.unwrap();
    assert!(first.author_trusted);
    assert_eq!(
        first.closed_at,
        Some(Utc.with_ymd_and_hms(2026, 10, 3, 10, 0, 0).unwrap())
    );
    reporter.gl.get_issue("g/p", 1).await.unwrap();
    let lookups = reporter
        .paths()
        .await
        .iter()
        .filter(|(_, p)| p.contains("/members/all/"))
        .count();
    assert_eq!(lookups, 1);

    for (levels_of, trusted) in [
        (HashMap::from([(7, 10)]), false),
        (HashMap::new(), false),
        (HashMap::from([(7, 30)]), true),
    ] {
        let rig = Rig::new(levels(levels_of)).await;
        assert_eq!(
            rig.gl.get_issue("g/p", 1).await.unwrap().author_trusted,
            trusted
        );
    }
}

#[tokio::test]
async fn project_bots_are_flagged() {
    let rig = Rig::new(move |_, _, _| {
        json(json!({ "iid": 1, "state": "opened", "author": { "username": "project_5_bot_abc" } }))
    })
    .await;
    let issue = rig.gl.get_issue("g/p", 1).await.unwrap();
    assert!(issue.author_is_bot);
    assert_eq!(issue.author, "project_5_bot_abc");
}

#[tokio::test]
async fn a_429_is_retried_after_retry_after_then_succeeds() {
    let count = Mutex::new(0);
    let rig = Rig::new(move |_, _, _| {
        let mut n = count.lock().unwrap();
        *n += 1;
        if *n <= 2 {
            ResponseTemplate::new(429)
                .insert_header("retry-after", "7")
                .set_body_string("slow down")
        } else {
            json(fixture("issue"))
        }
    })
    .await;
    assert_eq!(rig.gl.get_issue("g/p", 7).await.unwrap().number, 7);
    assert_eq!(rig.sleeps(), [7000, 7000]);
}

#[tokio::test]
async fn exhausted_retries_end_in_a_429_and_a_huge_wait_is_a_rate_limit() {
    let dead = Rig::new(move |_, _, _| {
        ResponseTemplate::new(429)
            .insert_header("retry-after", "1")
            .set_body_string("no")
    })
    .await;
    let err = dead.gl.get_issue("g/p", 7).await.unwrap_err();
    assert!(matches!(err, ForgeError::Rejected { status: 429, .. }));
    assert_eq!(dead.sleeps(), [1000, 1000, 1000]);

    let huge = Rig::new(move |_, _, _| {
        ResponseTemplate::new(429)
            .insert_header("retry-after", "99999")
            .set_body_string("no")
    })
    .await;
    let err = huge.gl.get_issue("g/p", 7).await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::RateLimited { status: 429, message, .. } if message.contains("rate limited for 99999000 ms"))
    );
}

#[tokio::test]
async fn pagination_refuses_a_link_to_another_origin() {
    let rig = Rig::new(move |_, _, _| {
        json(json!([])).insert_header("link", "<https://evil.test/x?page=2>; rel=\"next\"")
    })
    .await;
    let err = rig.gl.list_open_issues("g/p").await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::Unexpected { message } if message.contains("another origin"))
    );
    assert_eq!(rig.calls().await.len(), 1);
}

#[tokio::test]
async fn a_self_hosted_base_url_with_a_path_prefix_and_trailing_slash_keeps_the_prefix() {
    let rig = Rig::with_options("/gitlab/", Options::default(), |_, path, _| {
        assert_eq!(path, "/user");
        json(json!({ "username": "bot" }))
    })
    .await;
    assert_eq!(rig.gl.whoami().await.unwrap().as_deref(), Some("bot"));
    let requests = rig.server.received_requests().await.unwrap();
    assert_eq!(requests[0].url.path(), "/gitlab/api/v4/user");
}

#[tokio::test]
async fn a_503_on_a_read_is_retried_and_a_429_on_a_write_too() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&order);
    let rig = Rig::new(move |method, _, _| {
        let mut seen = seen.lock().unwrap();
        seen.push(method.to_owned());
        match seen.len() {
            1 => status(503, "x"),
            3 => ResponseTemplate::new(429).insert_header("retry-after", "2"),
            _ => json(json!({ "id": 1 })),
        }
    })
    .await;
    rig.gl.get_repository("g/p").await.unwrap();
    rig.gl.comment_on_issue("g/p", 1, "hi").await.unwrap();
    assert_eq!(*order.lock().unwrap(), ["GET", "GET", "POST", "POST"]);
    assert_eq!(rig.sleeps(), [500, 2000]);
}

#[tokio::test]
async fn a_request_that_hangs_times_out_with_a_transient_error() {
    let options = Options {
        timeout: std::time::Duration::from_millis(20),
        max_retries: 0,
        ..Options::default()
    };
    let rig = Rig::with_options("", options, |_, _, _| {
        json(json!({})).set_delay(std::time::Duration::from_millis(500))
    })
    .await;
    let err = rig.gl.get_issue("g/p", 1).await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::Transient { status: None, message } if message.contains("request timed out"))
    );
}
