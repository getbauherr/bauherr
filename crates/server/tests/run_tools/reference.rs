use bauherr_core::events::{AppEvent, CommentRole};
use bauherr_core::text::disclosure::DISCLOSURE;
use chrono::TimeDelta;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::engine_support::intake;
use crate::mcp_support::Mcp;

async fn item_of(mcp: &Mcp, record: i64) -> i64 {
    sqlx::query_scalar(
        "SELECT i.id FROM mirror_items i JOIN records r ON r.source_number = i.number WHERE r.id = $1",
    )
    .bind(record)
    .fetch_one(mcp.pool())
    .await
    .unwrap()
}

async fn comment(mcp: &Mcp, item: i64, minute: i64, author: &str, body: &str) {
    sqlx::query(
        "INSERT INTO mirror_comments (workspace_id, item_id, forge_id, author, body, forge_created_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(mcp.world().workspace)
    .bind(item)
    .bind(format!("c{minute}"))
    .bind(author)
    .bind(body)
    .bind(mcp.app().state.clock.now() + TimeDelta::minutes(minute))
    .execute(mcp.pool())
    .await
    .unwrap();
}

async fn commented(mcp: &Mcp, record: i64, message: i64, text: &str, files: i64) {
    let event = AppEvent::RequestCommented {
        message_id: message,
        author: "olaf".to_owned(),
        role: CommentRole::ProductOwner,
        text: text.to_owned(),
        files,
    };
    mcp.rig.append(record, event).await;
}

/// A conversation of the record with one sent message and one file on it: the ids of message and file.
async fn sent_file(mcp: &Mcp, record: i64, name: &str, content: &[u8]) -> (i64, i64, i64) {
    let ws = mcp.world().workspace;
    let conversation: i64 = sqlx::query_scalar(
        "INSERT INTO conversations (workspace_id, title, record_id) VALUES ($1, 'Request comments', $2) RETURNING id",
    )
    .bind(ws)
    .bind(record)
    .fetch_one(mcp.pool())
    .await
    .unwrap();
    let message: i64 = sqlx::query_scalar(
        "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text)
         VALUES ($1, $2, 'user', 'See the file') RETURNING id",
    )
    .bind(ws)
    .bind(conversation)
    .fetch_one(mcp.pool())
    .await
    .unwrap();
    let file: i64 = sqlx::query_scalar(
        "INSERT INTO conversation_files (workspace_id, conversation_id, message_id, name, content_type, byte_size,
           content)
         VALUES ($1, $2, $3, $4, 'text/plain', $5, $6) RETURNING id",
    )
    .bind(ws)
    .bind(conversation)
    .bind(message)
    .bind(name)
    .bind(i32::try_from(content.len()).unwrap())
    .bind(content)
    .fetch_one(mcp.pool())
    .await
    .unwrap();
    (conversation, message, file)
}

#[sqlx::test]
async fn the_source_is_the_issue_cut_to_its_limits_with_its_newest_thirty_comments(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let item = item_of(&mcp, id).await;
    sqlx::query("UPDATE mirror_items SET body = $2, author = 'olaf' WHERE id = $1")
        .bind(item)
        .bind(format!("{}é", "b".repeat(8000)))
        .execute(mcp.pool())
        .await
        .unwrap();
    for minute in 0..31 {
        let body = match minute {
            1 => format!("{}!", "c".repeat(2000)),
            2 => format!("\n {DISCLOSURE}\n\nThe factory wrote this."),
            _ => format!("comment {minute}"),
        };
        comment(&mcp, item, minute, "sam", &body).await;
    }

    let source = mcp.claimed().await.context["source"].clone();

    assert_eq!(
        source["issue"],
        json!({
            "number": 1, "title": "list is empty", "author": "olaf", "body": "b".repeat(8000), "bodyCut": true,
        })
    );
    assert_eq!(
        (&source["olderCommentsLeftOut"], &source["pull"]),
        (&json!(1), &json!(null))
    );
    let comments = source["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 30);
    assert_eq!(
        comments[0],
        json!({
            "author": "sam", "at": "2026-11-19T10:01:00.000Z", "factory": false, "body": "c".repeat(2000),
            "cut": true,
        })
    );
    assert_eq!(
        (
            &comments[1]["factory"],
            &comments[1]["cut"],
            &comments[2]["factory"]
        ),
        (&json!(true), &json!(false), &json!(false))
    );
    assert_eq!(comments[29]["body"], "comment 30");
}

#[sqlx::test]
async fn the_source_names_an_adopted_pull_request_and_is_missing_without_the_mirrored_issue(
    pool: PgPool,
) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let pull = mcp.rig.pull("fix").await;
    sqlx::query("UPDATE records SET data = jsonb_set(data, '{source,adopted}', $2) WHERE id = $1")
        .bind(id)
        .bind(json!({ "pr": pull.number }))
        .execute(mcp.pool())
        .await
        .unwrap();
    let session = mcp.session("builder", json!({})).await;

    let adopted = mcp.work(&session).await;
    sqlx::query("DELETE FROM mirror_items WHERE kind = 'issue'")
        .execute(mcp.pool())
        .await
        .unwrap();
    mcp.ok("submit", adopted.with(json!({ "result": intake() })))
        .await;
    let unmirrored = mcp.work(&session).await;

    assert_eq!(
        adopted.context["source"]["pull"],
        json!({ "number": pull.number, "title": "fix", "author": null, "body": "", "bodyCut": false })
    );
    assert_eq!(adopted.context["source"]["comments"], json!([]));
    assert_eq!(unmirrored.context["source"], json!(null));
    assert_eq!(unmirrored.context["similar"], json!([]));
}

#[sqlx::test]
async fn a_comment_on_the_request_is_handed_to_a_run_once(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let id = mcp.rig.fresh().await;
    let session = mcp.session("builder", json!({})).await;
    let news = async |work: &crate::mcp_support::Work| -> Vec<Value> {
        let beat = mcp.ok("heartbeat", work.lease()).await;
        let comments = beat["referenceData"]["newComments"].as_array().unwrap();
        comments
            .iter()
            .map(|comment| comment["text"].clone())
            .collect()
    };

    commented(&mcp, id, 1, "Before the run", 0).await;
    let work = mcp.work(&session).await;
    let packed = work.context["newComments"].clone();
    assert_eq!(packed.as_array().unwrap().len(), 1);
    assert_eq!(
        packed[0],
        json!({
            "id": packed[0]["id"], "at": packed[0]["at"], "author": "olaf", "role": "product-owner",
            "text": "Before the run", "files": [],
        })
    );
    assert_eq!(news(&work).await, [""; 0]);

    commented(&mcp, id, 2, "While it runs", 0).await;
    assert_eq!(news(&work).await, ["While it runs"]);
    assert_eq!(news(&work).await, [""; 0]);

    commented(&mcp, id, 3, "After the last heartbeat", 0).await;
    mcp.ok("submit", work.with(json!({ "result": intake() })))
        .await;
    let next = mcp.work(&session).await;
    assert_eq!(
        next.context["newComments"][0]["text"],
        "After the last heartbeat"
    );
    assert_eq!(mcp.rig.view(id).await.count("run.comments.delivered"), 3);
}

#[sqlx::test]
async fn fetch_file_returns_a_file_of_a_comment_on_the_ticket_of_the_run(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    let (id, other) = (mcp.rig.fresh().await, mcp.rig.fresh().await);
    let (conversation, message, file) = sent_file(&mcp, id, "notes.txt", b"hello").await;
    let (_, _, foreign) = sent_file(&mcp, other, "secret.txt", b"no").await;
    commented(&mcp, id, message, "See the file", 1).await;
    let session = mcp.session("builder", json!({ "capacity": 2 })).await;

    let work = mcp.work(&session).await;
    let fetched = mcp
        .ok("fetch_file", work.with(json!({ "fileId": file })))
        .await;
    let refused = mcp
        .refused("fetch_file", work.with(json!({ "fileId": foreign })))
        .await;

    assert_eq!(
        work.context["commentFiles"],
        json!([{
            "id": file, "conversationId": conversation, "name": "notes.txt", "contentType": "text/plain",
            "bytes": 5,
        }])
    );
    assert_eq!(
        work.context["newComments"][0]["files"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fetched,
        json!({ "name": "notes.txt", "contentType": "text/plain", "bytes": 5, "base64": "aGVsbG8=" })
    );
    assert_eq!(
        refused,
        format!("File {foreign} is not on a comment of this ticket: use an id from commentFiles.")
    );
}

#[sqlx::test]
async fn search_finds_mirrored_items_of_the_product_of_the_run(pool: PgPool) {
    let mcp = Mcp::new(pool).await;
    mcp.rig
        .bench
        .issues(&["the export is slow", "the list is slow"])
        .await;
    mcp.rig.fresh().await;
    let work = mcp.claimed().await;
    let search = async |fields: Value| mcp.ok("search", work.with(fields)).await;

    let found = search(json!({ "query": "list" })).await;
    let one = search(json!({ "query": "list", "limit": 1 })).await;
    let none = search(json!({ "query": "zebra" })).await;

    let titles: Vec<&str> = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["the list is slow", "list is empty"]);
    let first = &found["items"][1];
    assert_eq!(
        *first,
        json!({
            "id": first["id"], "repo": "acme/app", "number": 3, "kind": "issue", "title": "list is empty",
            "state": "open", "url": "", "rank": first["rank"],
        })
    );
    assert!(first["rank"].as_f64().unwrap() > 0.0);
    assert_eq!(found["knowledge"], json!([]));
    assert_eq!(one["items"].as_array().unwrap().len(), 1);
    assert_eq!(none, json!({ "items": [], "knowledge": [] }));
}
