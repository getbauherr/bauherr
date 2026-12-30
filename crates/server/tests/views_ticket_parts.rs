#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use bauherr_server::conversations::store::{NewFile, create_conversation, store_file};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{Item, mirror_item, seed};

async fn page(app: &TestApp, cookie: &str, id: i64) -> Value {
    let reply = app.get_as(cookie, &format!("/api/tickets/{id}")).await;
    assert_eq!(reply.status, 200);
    reply.json()
}

async fn message(app: &TestApp, workspace: i64, conversation: i64, role: &str, text: &str) {
    sqlx::query(
        "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text) VALUES ($1, $2, $3, $4)",
    )
    .bind(workspace)
    .bind(conversation)
    .bind(role)
    .bind(text)
    .execute(&app.pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn checks_other_pulls_and_proofs_belong_to_the_page_of_their_ticket(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, admin) = app.signed_in("admin@example.com", "admin").await;
    let cookie = format!("{admin}; bauherr-ws=alpha");
    let ws = world.alpha.workspace;
    let t = world.tickets;

    for (name, conclusion) in [("lint", "success"), ("test", "failure")] {
        sqlx::query(
            "INSERT INTO mirror_checks (workspace_id, item_id, sha, name, status, conclusion) \
             VALUES ($1, $2, 'abc123', $3, 'completed', $4)",
        )
        .bind(ws)
        .bind(world.pull_item)
        .bind(name)
        .bind(conclusion)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO mirror_checks (workspace_id, item_id, sha, name, status) VALUES ($1, $2, 'old', 'stale', 'queued')",
    )
    .bind(ws)
    .bind(world.pull_item)
    .execute(&app.pool)
    .await
    .unwrap();
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        "acme/app",
        Item::pull(51, "Second try", vec![4]),
    )
    .await;

    let building = page(&app, &cookie, t.building).await;
    let pull = &building["view"]["pullRequest"];
    let names: Vec<&str> = pull["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["lint", "test"],
        "the checks of the head commit only"
    );
    assert_eq!(pull["checks"][1]["conclusion"], "failure");
    let others = building["view"]["otherPulls"].as_array().unwrap();
    assert_eq!(others.len(), 1);
    assert_eq!(others[0]["number"], 51);

    sqlx::query(
        "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, body) \
         VALUES ($1, $2, 'c1', 'output', 'runner', 'abc123', 'ok'), ($1, $2, 'c1', 'link', 'session', 'abc123', NULL), \
                ($1, $2, 'c2', 'output', 'runner', 'abc123', 'fine')",
    )
    .bind(ws)
    .bind(t.building)
    .execute(&app.pool)
    .await
    .unwrap();
    let proofs = page(&app, &cookie, t.building).await["view"]["proofs"].clone();
    let groups = proofs.as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["criterion"], "c1");
    assert_eq!(groups[0]["proofs"].as_array().unwrap().len(), 2);

    let beta_page = app
        .get_as(
            &cookie.replace("alpha", "beta"),
            &format!("/api/tickets/{}", t.building),
        )
        .await;
    assert_eq!(
        beta_page.status, 404,
        "another Workspace never sees the proofs"
    );
}

#[sqlx::test]
async fn the_steering_conversation_and_the_comments_of_a_request_reach_the_page(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, admin) = app.signed_in("admin@example.com", "admin").await;
    let cookie = format!("{admin}; bauherr-ws=alpha");
    let ws = world.alpha.workspace;
    let id = world.tickets.building;

    let steer = create_conversation(&app.pool, ws, &format!("Ticket {id} steering"), Some(id))
        .await
        .unwrap();
    message(&app, ws, steer, "user", "Please use the new API").await;
    let elsewhere = create_conversation(
        &app.pool,
        world.beta.workspace,
        &format!("Ticket {id} steering"),
        Some(id),
    )
    .await
    .unwrap();
    message(&app, world.beta.workspace, elsewhere, "user", "Foreign").await;

    let comments = create_conversation(&app.pool, ws, &format!("Request {id} comments"), Some(id))
        .await
        .unwrap();
    let note: i64 = sqlx::query_scalar(
        "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text) \
         VALUES ($1, $2, 'user', 'A comment') RETURNING id",
    )
    .bind(ws)
    .bind(comments)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let file = store_file(
        &app.pool,
        &NewFile {
            workspace: ws,
            conversation_id: comments,
            name: "a.txt",
            content_type: "text/plain",
            bytes: b"hi",
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE conversation_files SET message_id = $1 WHERE id = $2")
        .bind(note)
        .bind(file.id)
        .execute(&app.pool)
        .await
        .unwrap();
    common::event(
        &app.pool,
        ws,
        id,
        views_support::ago(30),
        "request.commented",
        "reporter",
        &json!({ "messageId": note, "author": "Pat", "role": "product-owner", "text": "A comment", "files": 1 }),
    )
    .await;

    let body = page(&app, &cookie, id).await;
    let steer_texts: Vec<&str> = body["steer"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(steer_texts, ["Please use the new API"]);
    let comments = body["view"]["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0]["text"], "A comment");
    assert_eq!(comments[0]["files"][0]["name"], "a.txt");
    assert_eq!(body["view"]["commentFiles"].as_array().unwrap().len(), 1);
}
