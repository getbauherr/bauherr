#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod requests_support;
mod writer_support;

use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::{Request, StatusCode};
use bauherr_forge::ForgeRead;
use bauherr_forge::fake::Op;
use bauherr_server::state::LlmError;
use common::{ORIGIN_URL, REPO, Reply, TestApp, World, assignment, membership, product};
use requests_support::bug;
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;

struct Rig {
    app: TestApp,
    world: World,
    other: i64,
    /// A Product owner of `world.product`.
    owner: String,
    /// A Product owner of another Product of the same Workspace.
    stranger: String,
    bauherr: String,
    /// A Bauherr of another Workspace only.
    outsider: String,
    _pack: TempDir,
}

impl Rig {
    async fn new(pool: PgPool) -> Self {
        let pack = tempfile::tempdir().unwrap();
        std::fs::create_dir(pack.path().join("skills")).unwrap();
        std::fs::write(pack.path().join("skills/request.md"), "skill").unwrap();
        let app = TestApp::with_flags(pool, &["--pack-dir", pack.path().to_str().unwrap()]);
        let world = World::seed(&app.pool, "alpha").await;
        let other = product(&app.pool, world.workspace, "q").await;
        let beta = common::workspace(&app.pool, "beta").await;
        let mut owners = Vec::new();
        for (email, assigned) in [("po@example.com", world.product), ("s@example.com", other)] {
            let (id, cookie) = app.signed_in(email, "product-owner").await;
            membership(&app.pool, id, world.workspace, "products").await;
            assignment(&app.pool, id, world.workspace, assigned).await;
            owners.push(cookie);
        }
        let (id, bauherr) = app.signed_in("b@example.com", "bauherr").await;
        membership(&app.pool, id, world.workspace, "workspace").await;
        let (id, outsider) = app.signed_in("x@example.com", "bauherr").await;
        membership(&app.pool, id, beta, "workspace").await;
        let stranger = owners.pop().unwrap();
        let owner = owners.pop().unwrap();
        Self {
            app,
            world,
            other,
            owner,
            stranger,
            bauherr,
            outsider,
            _pack: pack,
        }
    }

    async fn draft(&self, cookie: &str) -> i64 {
        let body = json!({ "product": self.world.product });
        let reply = self.app.post_as(cookie, "/api/requests", &body).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
        reply.json()["id"].as_i64().unwrap()
    }

    async fn act(&self, cookie: &str, id: i64, body: Value) -> Reply {
        let path = format!("/api/requests/{id}");
        self.app.post_as(cookie, &path, &body).await
    }

    async fn say(&self, cookie: &str, id: i64, text: &str) -> Reply {
        let body = json!({ "action": "message", "text": text, "fileIds": [] });
        self.act(cookie, id, body).await
    }

    /// A request sent by the owner: its record.
    async fn sent(&self) -> i64 {
        let id = self.draft(&self.owner).await;
        self.app.llm.answer(bug().to_string());
        assert_eq!(self.say(&self.owner, id, "It stops").await.status, 200);
        let reply = self.act(&self.owner, id, json!({ "action": "send" })).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(reply.json()["draft"]["state"], "sent");
        sqlx::query_scalar("SELECT record_id FROM request_drafts WHERE conversation_id = $1")
            .bind(id)
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }

    async fn comments(&self, number: i64) -> Vec<String> {
        let comments = self.app.forge.list_issue_comments(REPO, number, None).await;
        comments.unwrap().into_iter().map(|c| c.body).collect()
    }
}

fn sentence(reply: &Reply) -> (u16, String) {
    let text = reply.json()["error"].as_str().unwrap_or("").to_owned();
    (reply.status.as_u16(), text)
}

#[sqlx::test]
async fn a_request_starts_takes_turns_and_is_sent_once(pool: PgPool) {
    let rig = Rig::new(pool).await;
    rig.sent().await;
    let issues = rig.app.forge.issues(REPO);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].title, "Export stops for big cities");

    let id = rig.draft(&rig.bauherr).await;
    let typed = rig
        .act(
            &rig.bauherr,
            id,
            json!({ "action": "type", "type": "chore" }),
        )
        .await;
    assert_eq!(typed.json()["draft"]["type"], "chore", "{}", typed.text());
    let closed = rig
        .act(&rig.bauherr, id, json!({ "action": "close" }))
        .await;
    assert_eq!(closed.json()["draft"]["state"], "closed");
}

#[sqlx::test]
async fn starting_a_request_is_refused_outside_the_persons_reach(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let body = json!({ "product": rig.world.product });
    for body in [&body, &json!({})] {
        let reply = rig.app.post("/api/requests", body).await;
        assert_eq!(sentence(&reply), (401, "Sign in first.".to_owned()));
    }
    for body in [
        json!({}),
        json!({ "product": 0 }),
        json!({ "product": "1" }),
    ] {
        let reply = rig.app.post_as(&rig.owner, "/api/requests", &body).await;
        assert_eq!(sentence(&reply), (400, "Send the product.".to_owned()));
    }
    let nothing = json!({ "product": 9999 });
    for (cookie, body) in [
        (&rig.stranger, &body),
        (&rig.outsider, &body),
        (&rig.bauherr, &nothing),
    ] {
        let reply = rig.app.post_as(cookie, "/api/requests", body).await;
        assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
    }
}

#[sqlx::test]
async fn an_action_answers_the_sentence_of_its_refusal(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft(&rig.owner).await;
    let send = json!({ "action": "send" });
    let join = json!({ "action": "join" });
    for body in [
        json!({}),
        json!({ "action": "dance" }),
        json!({ "action": "type", "type": "wish" }),
        json!({ "action": "message", "text": "a", "fileIds": [0] }),
    ] {
        let reply = rig.act(&rig.owner, id, body).await;
        assert_eq!(sentence(&reply), (400, "Send an action.".to_owned()));
    }
    let empty = rig.say(&rig.owner, id, " ").await;
    assert_eq!(sentence(&empty), (400, "The message is empty.".to_owned()));
    let long = rig.say(&rig.owner, id, &"a".repeat(10_001)).await;
    assert_eq!(
        sentence(&long),
        (413, "The message is too long.".to_owned())
    );
    let early = rig.act(&rig.owner, id, send.clone()).await;
    let expected = "This request cannot be sent.".to_owned();
    assert_eq!(sentence(&early), (400, expected));
    rig.act(&rig.owner, id, json!({ "action": "type", "type": "bug" }))
        .await;
    let (status, text) = sentence(&rig.act(&rig.owner, id, send.clone()).await);
    assert_eq!(status, 400);
    assert!(text.starts_with("Still missing: "), "{text}");
    let none = rig.act(&rig.owner, id, join.clone()).await;
    let expected = "There is no open request to join.".to_owned();
    assert_eq!(sentence(&none), (400, expected));
    rig.app
        .llm
        .fail(LlmError::ModelUnavailable("The model is away.".to_owned()));
    let away = rig.say(&rig.owner, id, "It breaks").await;
    assert_eq!(sentence(&away), (502, "The model is away.".to_owned()));

    for cookie in [&rig.stranger, &rig.outsider] {
        let reply = rig.act(cookie, id, send.clone()).await;
        assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
    }
    let unsigned = rig.app.post(&format!("/api/requests/{id}"), &send).await;
    assert_eq!(unsigned.status, 401);
    for path in ["/api/requests/abc", "/api/requests/999"] {
        assert_eq!(rig.app.post_as(&rig.owner, path, &send).await.status, 404);
    }

    rig.act(&rig.owner, id, json!({ "action": "close" })).await;
    let turn = rig.say(&rig.owner, id, "more").await;
    let expected = "This request is closed: start a new one.".to_owned();
    assert_eq!(sentence(&turn), (400, expected));
    for body in [join, json!({ "action": "type", "type": "bug" })] {
        let reply = rig.act(&rig.owner, id, body).await;
        let expected = "This request is already finished.".to_owned();
        assert_eq!(sentence(&reply), (400, expected));
    }
}

#[sqlx::test]
async fn a_forge_that_refuses_the_issue_answers_502(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.draft(&rig.owner).await;
    rig.app.llm.answer(bug().to_string());
    rig.say(&rig.owner, id, "It stops").await;
    rig.app.forge.fail(writer_support::failing(
        Op::CreateIssue,
        writer_support::github("POST", 500, "down"),
        None,
    ));
    let reply = rig.act(&rig.owner, id, json!({ "action": "send" })).await;
    let (status, text) = sentence(&reply);
    assert_eq!(status, 502, "{text}");
    assert_ne!(text, "");
}

#[sqlx::test]
async fn a_similar_open_request_is_joined(pool: PgPool) {
    let rig = Rig::new(pool).await;
    rig.sent().await;
    let id = rig.draft(&rig.bauherr).await;
    let offered = rig
        .say(&rig.bauherr, id, "Export stops for big cities")
        .await;
    let number = offered.json()["draft"]["offer"]["number"].as_i64();
    let number = number.unwrap_or_else(|| panic!("{}", offered.text()));
    let joined = rig.act(&rig.bauherr, id, json!({ "action": "join" })).await;
    assert_eq!(
        joined.json()["draft"]["state"],
        "joined",
        "{}",
        joined.text()
    );
    assert!(rig.comments(number).await[0].contains("The Bauherr has the same request"));
}

#[sqlx::test]
async fn a_readable_product_is_remembered(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let path = "/api/requests/product";
    let body = json!({ "product": rig.world.product });
    let reply = rig.app.post_as(&rig.owner, path, &body).await;
    assert_eq!(reply.status, 204);
    let cookie = format!(
        "bauherr-request-product={}; Path=/; Max-Age=31536000; SameSite=Lax",
        rig.world.product
    );
    assert_eq!(reply.headers[SET_COOKIE], cookie.as_str());
    for body in [json!({ "product": rig.other }), json!({})] {
        let reply = rig.app.post_as(&rig.owner, path, &body).await;
        assert_eq!(reply.status, 404);
        assert!(!reply.headers.contains_key(SET_COOKIE));
    }
    assert_eq!(rig.app.post(path, &body).await.status, 401);
}

#[sqlx::test]
async fn a_sent_request_takes_comments_from_those_who_may_open_it(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let record = rig.sent().await;
    let base = format!("/api/requests/records/{record}");
    let conversation = format!("{base}/conversation");
    let comments = format!("{base}/comments");
    let first = rig.app.post_as(&rig.owner, &conversation, &json!({})).await;
    assert_eq!(first.status, 200, "{}", first.text());
    let id = first.json()["id"].as_i64().unwrap();
    let again = rig
        .app
        .post_as(&rig.bauherr, &conversation, &json!({}))
        .await;
    assert_eq!(again.json()["id"], id);

    let comment = |conversation: i64, text: &str, files: &[i64]| json!({ "conversationId": conversation, "text": text, "fileIds": files });
    let body = comment(id, "Any news?", &[]);
    let ok = rig.app.post_as(&rig.owner, &comments, &body).await;
    assert_eq!((ok.status.as_u16(), ok.json()), (200, json!({})));
    let number = rig.app.forge.issues(REPO)[0].number;
    assert!(rig.comments(number).await[0].contains("Any news?"));

    let many: Vec<i64> = (1..=11).collect();
    let bad = "Write a comment or attach a file.";
    let cases = [
        (json!({}), bad),
        (comment(0, "a", &[]), bad),
        (comment(id, &"a".repeat(10_001), &[]), bad),
        (comment(id, "a", &many), bad),
        (comment(id, " ", &[]), "The message is empty."),
        (
            comment(id + 999, "a", &[]),
            "This conversation does not belong to the request.",
        ),
    ];
    for (body, expected) in cases {
        let reply = rig.app.post_as(&rig.owner, &comments, &body).await;
        assert_eq!(sentence(&reply), (200, expected.to_owned()));
    }

    for path in [&conversation, &comments] {
        assert_eq!(rig.app.post(path, &body).await.status, 401);
        for cookie in [&rig.stranger, &rig.outsider] {
            let reply = rig.app.post_as(cookie, path, &body).await;
            assert_eq!((reply.status.as_u16(), reply.text()), (404, String::new()));
        }
    }
    for path in [
        "/api/requests/records/999/comments",
        "/api/requests/records/x/conversation",
    ] {
        assert_eq!(rig.app.post_as(&rig.owner, path, &body).await.status, 404);
    }
}

#[sqlx::test]
async fn a_write_needs_the_same_origin_and_json(pool: PgPool) {
    let rig = Rig::new(pool).await;
    for path in [
        "/api/requests",
        "/api/requests/1",
        "/api/requests/product",
        "/api/requests/records/1/conversation",
        "/api/requests/records/1/comments",
    ] {
        for (origin, content_type, status) in [
            ("https://evil.example", "application/json", 404),
            (ORIGIN_URL, "text/plain", 415),
        ] {
            let request = Request::post(path)
                .header(ORIGIN, origin)
                .header(CONTENT_TYPE, content_type)
                .header(COOKIE, &rig.owner)
                .body(Body::from("{}"))
                .unwrap();
            assert_eq!(rig.app.send(request).await.status, status, "{path}");
        }
    }
}
