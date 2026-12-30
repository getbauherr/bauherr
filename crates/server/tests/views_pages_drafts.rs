#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use common::{TestApp, account, membership};
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{Seeded, seed};

struct Draft {
    conversation: i64,
    sent_file: i64,
}

async fn draft(app: &TestApp, workspace: i64, product: i64, data: Value) -> Draft {
    let pool = &app.pool;
    let conversation: i64 = sqlx::query_scalar(
        "INSERT INTO conversations (workspace_id, title) VALUES ($1, 'New request') RETURNING id",
    )
    .bind(workspace)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO request_drafts (workspace_id, conversation_id, product_id, state, data, issue_number, created_by) \
         VALUES ($1, $2, $3, 'open', $4, 12, 'rita@example.com')",
    )
    .bind(workspace)
    .bind(conversation)
    .bind(product)
    .bind(data)
    .execute(pool)
    .await
    .unwrap();
    let mut messages = Vec::new();
    for (role, text) in [
        ("user", "The export fails"),
        ("assistant", "Where does it fail?"),
    ] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text) VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(workspace)
        .bind(conversation)
        .bind(role)
        .bind(text)
        .fetch_one(pool)
        .await
        .unwrap();
        messages.push(id);
    }
    let mut files = Vec::new();
    for (name, message) in [("shot.png", Some(messages[0])), ("later.png", None)] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO conversation_files (workspace_id, conversation_id, message_id, name, content_type, byte_size, content) \
             VALUES ($1, $2, $3, $4, 'image/png', 12, $5) RETURNING id",
        )
        .bind(workspace)
        .bind(conversation)
        .bind(message)
        .bind(name)
        .bind(views_support::PNG.as_slice())
        .fetch_one(pool)
        .await
        .unwrap();
        files.push(id);
    }
    Draft {
        conversation,
        sent_file: files[0],
    }
}

fn bug_data() -> Value {
    json!({
        "type": "bug", "typeConfirmed": true, "title": "Export fails", "summary": "",
        "fields": { "happened": "It stops at 90 percent", "where": "Reports" },
        "rounds": 1,
        "questions": [{ "field": "steps", "text": "How do you start it?", "options": ["Button"], "suggested": "Button" }],
        "offered": false, "offer": null, "joined": null, "answer": null
    })
}

async fn world(app: &TestApp) -> (Seeded, Draft, Draft) {
    let world = seed(app).await;
    let own = draft(app, world.alpha.workspace, world.alpha.product, bug_data()).await;
    let other = draft(app, world.alpha.workspace, world.other_product, bug_data()).await;
    (world, own, other)
}

#[sqlx::test]
async fn the_state_of_a_draft_holds_its_messages_and_the_draft_view(pool: PgPool) {
    let app = TestApp::new(pool);
    let (world, own, _) = world(&app).await;
    let cookie = app.session(world.bauherr).await;

    let reply = app
        .get_as(&cookie, &format!("/api/requests/{}", own.conversation))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(
        messages
            .iter()
            .map(|m| (m["role"].as_str().unwrap(), m["text"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("user", "The export fails"),
            ("assistant", "Where does it fail?")
        ]
    );
    assert!(messages[0]["createdAt"].as_str().unwrap().ends_with('Z'));
    assert_eq!(messages[0]["files"].as_array().unwrap().len(), 1);
    assert_eq!(messages[0]["files"][0]["id"], own.sent_file);
    assert_eq!(messages[0]["files"][0]["contentType"], "image/png");
    assert!(messages[1]["files"].as_array().unwrap().is_empty());

    let draft = &body["draft"];
    assert_eq!(draft["state"], "open");
    assert_eq!(draft["type"], "bug");
    assert_eq!(draft["typeWord"], "Something is broken (bug)");
    assert_eq!(draft["title"], "Export fails");
    assert_eq!(
        draft["fields"][0],
        json!({ "key": "happened", "label": "What happened", "value": "It stops at 90 percent" })
    );
    assert_eq!(draft["fields"][1]["value"], "");
    assert_eq!(
        draft["missing"],
        json!(["What was expected", "Steps to reproduce", "How often"])
    );
    assert_eq!(draft["complete"], false);
    assert_eq!(draft["questions"][0]["field"], "steps");
    let names: Vec<_> = draft["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["shot.png", "later.png"],
        "the draft lists every file, sent or not"
    );
    assert_eq!(
        (draft["issueNumber"].as_i64(), draft["rounds"].as_i64()),
        (Some(12), Some(1))
    );
    assert!(draft["offer"].is_null() && draft["joined"].is_null() && draft["answer"].is_null());
}

#[sqlx::test]
async fn a_draft_is_found_only_by_those_who_may_open_requests_of_its_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let (world, own, other) = world(&app).await;
    let beta = draft(&app, world.beta.workspace, world.beta.product, bug_data()).await;
    let path = |draft: &Draft| format!("/api/requests/{}", draft.conversation);
    let bauherr = app.session(world.bauherr).await;
    let owner = app.session(world.product_owner).await;

    assert_eq!(app.get_as(&owner, &path(&own)).await.status, StatusCode::OK);
    for (who, cookie, draft) in [
        ("the Product owner, another Product", &owner, &other),
        ("a Bauherr, another Workspace", &bauherr, &beta),
        ("the Product owner, another Workspace", &owner, &beta),
    ] {
        let reply = app.get_as(cookie, &path(draft)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{who}");
        assert!(reply.text().is_empty(), "{who}");
    }
    for path in [
        "/api/requests/999999",
        "/api/requests/abc",
        "/api/requests/0",
        "/api/requests/-3",
    ] {
        assert_eq!(
            app.get_as(&bauherr, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(app.get(&path(&own)).await.status, StatusCode::UNAUTHORIZED);
}

fn ids(list: &Value) -> Vec<i64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect()
}

#[sqlx::test]
async fn a_new_request_offers_the_products_of_the_workspace_and_picks_one(pool: PgPool) {
    let app = TestApp::new(pool);
    let (world, _, other) = world(&app).await;
    let cookie = app.session(world.bauherr).await;
    let both = [world.alpha.product, world.other_product];

    let plain = app.get_as(&cookie, "/api/requests/new").await.json();
    assert_eq!(plain["workspace"], world.alpha.workspace);
    assert_eq!(ids(&plain["products"]), both);
    assert_eq!(plain["products"][0]["name"], "p");
    assert_eq!(
        plain["product"], world.alpha.product,
        "the first Product by name"
    );
    assert!(plain["resumed"].is_null());

    let asked = app
        .get_as(
            &cookie,
            &format!("/api/requests/new?product={}", world.other_product),
        )
        .await
        .json();
    assert_eq!(asked["product"], world.other_product);
    let remembered = app
        .get_as(
            &format!("{cookie}; bauherr-request-product={}", world.other_product),
            "/api/requests/new",
        )
        .await
        .json();
    assert_eq!(remembered["product"], world.other_product);
    let unknown = app
        .get_as(&cookie, "/api/requests/new?product=999999")
        .await
        .json();
    assert_eq!(unknown["product"], world.alpha.product);

    let resumed = app
        .get_as(
            &cookie,
            &format!(
                "/api/requests/new?draft={}&product={}",
                other.conversation, world.alpha.product
            ),
        )
        .await
        .json();
    assert_eq!(
        resumed["product"], world.other_product,
        "the Product of the draft wins"
    );
    assert_eq!(resumed["resumed"]["id"], other.conversation);
    assert_eq!(resumed["resumed"]["product"], world.other_product);
    assert_eq!(resumed["resumed"]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(resumed["resumed"]["draft"]["title"], "Export fails");
}

#[sqlx::test]
async fn a_draft_of_another_workspace_or_an_unreachable_product_is_not_resumed(pool: PgPool) {
    let app = TestApp::new(pool);
    let (world, _, other) = world(&app).await;
    let beta = draft(&app, world.beta.workspace, world.beta.product, bug_data()).await;
    let bauherr = app.session(world.bauherr).await;
    let owner = app.session(world.product_owner).await;

    for draft in ["999999", "abc", "1.5", ""] {
        let reply = app
            .get_as(&bauherr, &format!("/api/requests/new?draft={draft}"))
            .await
            .json();
        assert!(reply["resumed"].is_null(), "{draft}");
    }
    let foreign = app
        .get_as(
            &bauherr,
            &format!("/api/requests/new?draft={}", beta.conversation),
        )
        .await
        .json();
    assert!(foreign["resumed"].is_null());
    assert_eq!(foreign["workspace"], world.alpha.workspace);

    let assigned = app.get_as(&owner, "/api/requests/new").await.json();
    assert_eq!(
        ids(&assigned["products"]),
        [world.alpha.product],
        "a Product owner is offered the assigned Products"
    );
    let unreachable = app
        .get_as(
            &owner,
            &format!("/api/requests/new?draft={}", other.conversation),
        )
        .await
        .json();
    assert!(unreachable["resumed"].is_null());
}

#[sqlx::test]
async fn without_a_workspace_or_an_assignment_there_is_nothing_to_ask_for(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let (_, nowhere) = app.signed_in("nowhere@example.com", "bauherr").await;
    let empty = account(&app.pool, "empty@example.com", "product-owner").await;
    membership(&app.pool, empty, world.alpha.workspace, "products").await;
    let empty = app.session(empty).await;

    let none = app.get_as(&nowhere, "/api/requests/new").await.json();
    assert_eq!(
        none,
        json!({ "workspace": null, "products": [], "product": null, "resumed": null })
    );

    let reply = app.get_as(&empty, "/api/requests/new").await.json();
    assert_eq!(reply["workspace"], world.alpha.workspace);
    assert_eq!(
        (
            reply["products"].as_array().unwrap().len(),
            &reply["product"]
        ),
        (0, &Value::Null)
    );

    let portal = app.get_as(&empty, "/api/requests").await;
    assert_eq!(portal.status, StatusCode::OK);
    let portal = portal.json();
    assert!(portal["product"].is_null() && portal["list"].as_array().unwrap().is_empty());
    assert!(portal["counts"].is_null());
}
