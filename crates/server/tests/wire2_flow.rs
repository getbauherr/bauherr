#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod mcp_support;
mod mirror_support;
mod writer_support;

use std::fmt::Write as _;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bauherr_forge::ForgeRead;
use bauherr_server::jobs::{Handlers, Worker};
use bauherr_server::secrets::encrypt;
use chrono::TimeDelta;
use common::{NOW, REPO, at};
use engine_support::{brief, intake};
use hmac::{Hmac, KeyInit, Mac};
use mcp_support::{agent_key, call, personal_key};
use mirror_support::Mirror;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

const SECRET: &str = "test-hook-secret";

fn sign(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body);
    let mut signature = String::from("sha256=");
    for byte in mac.finalize().into_bytes() {
        write!(signature, "{byte:02x}").unwrap();
    }
    signature
}

/// The server as it runs, with a Product that finished its first import a month ago.
async fn site(pool: PgPool) -> (Mirror, Worker) {
    let m = Mirror::new(pool).await;
    let pool = &m.app.pool;
    sqlx::query("UPDATE connections SET webhook_secret = $1")
        .bind(encrypt(&m.app.state.keys, SECRET).unwrap())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ticket_sources SET imported_at = $1")
        .bind(at(NOW))
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE products SET connected_at = $1")
        .bind(at(NOW) - TimeDelta::days(30))
        .execute(pool)
        .await
        .unwrap();
    let worker = Worker::new(m.app.state.clone(), Handlers::standard());
    (m, worker)
}

async fn deliver(m: &Mirror, number: i64) {
    let body = json!({ "repository": { "full_name": REPO }, "issue": { "number": number } });
    let body = body.to_string().into_bytes();
    let request = Request::post(format!("/api/hooks/{}", m.world.connection))
        .header("x-github-event", "issues")
        .header("x-hub-signature-256", sign(&body))
        .body(Body::from(body))
        .unwrap();
    assert_eq!(m.app.send(request).await.status, StatusCode::ACCEPTED);
}

/// Stage and who the Ticket waits on.
async fn place(m: &Mirror, record: i64) -> (String, String) {
    sqlx::query_as("SELECT stage, waiting_on FROM records WHERE id = $1")
        .bind(record)
        .fetch_one(&m.app.pool)
        .await
        .unwrap()
}

/// Stage and status of every run, oldest first.
async fn runs(m: &Mirror) -> Vec<(String, String)> {
    sqlx::query_as("SELECT stage, status FROM stage_runs ORDER BY id")
        .fetch_all(&m.app.pool)
        .await
        .unwrap()
}

fn pairs(found: &[(&str, &str)]) -> Vec<(String, String)> {
    found
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

/// Claims the next run of the session, beats once and hands in `result`; returns the stage it worked.
async fn work(m: &Mirror, key: &str, session: &str, result: Value) -> String {
    let next = call(&m.app, key, "next_work", json!({ "session": session }))
        .await
        .unwrap();
    assert_eq!(next["status"], "work", "{next}");
    let lease = json!({ "runId": next["runId"], "leaseToken": next["leaseToken"] });
    let mut beat = lease.clone();
    beat["step"] = json!("Reading the issue");
    let beat = call(&m.app, key, "heartbeat", beat).await.unwrap();
    assert!(beat["leaseExpiresAt"].is_string(), "{beat}");
    let mut submit = lease;
    submit["result"] = result;
    let submitted = call(&m.app, key, "submit", submit).await.unwrap();
    assert_eq!(submitted, json!({ "status": "accepted" }));
    next["context"]["stage"].as_str().unwrap().to_owned()
}

#[sqlx::test]
async fn an_issue_on_the_forge_becomes_a_ticket_an_agent_works_the_owner_approves_and_the_forge_shows_it(
    pool: PgPool,
) {
    let (m, worker) = site(pool).await;
    m.issue("The list is empty").await;

    deliver(&m, 1).await;
    assert_eq!(m.numbers(REPO).await, [0; 0]);
    let tick = worker.tick().await.unwrap();

    assert_eq!((tick.jobs, tick.schedules), (1, Vec::new()));
    assert_eq!(m.numbers(REPO).await, [1], "the Mirror stored the issue");
    let record: i64 = sqlx::query_scalar("SELECT id FROM records WHERE source_number = 1")
        .fetch_one(&m.app.pool)
        .await
        .expect("intake entered the issue");
    assert_eq!(place(&m, record).await, pairs(&[("intake", "agents")])[0]);
    assert_eq!(runs(&m).await, pairs(&[("intake", "queued")]));

    let key = agent_key(&m.app, m.world.account, m.world.workspace).await;
    let connect = json!({ "role": "builder", "clientSession": "wire2-session" });
    let connected = call(&m.app, &key, "connect", connect).await.unwrap();
    let session = connected["session"].as_str().unwrap();

    assert_eq!(work(&m, &key, session, intake()).await, "intake");
    assert_eq!(place(&m, record).await, pairs(&[("brief", "agents")])[0]);
    assert_eq!(
        runs(&m).await,
        pairs(&[("intake", "submitted"), ("brief", "queued")])
    );
    assert!(
        m.forge
            .list_issue_comments(REPO, 1, None)
            .await
            .unwrap()
            .is_empty(),
        "nothing is said on the forge before the Brief stands"
    );

    assert_eq!(work(&m, &key, session, brief(false)).await, "brief");
    assert_eq!(place(&m, record).await, pairs(&[("brief", "owner")])[0]);
    let card: Value = sqlx::query_scalar("SELECT card FROM records WHERE id = $1")
        .bind(record)
        .fetch_one(&m.app.pool)
        .await
        .unwrap();
    let owner = personal_key(&m.app, m.world.account).await;
    let approve =
        json!({ "record": record, "ask": card["card"], "choice": "approve", "seq": card["seq"] });
    call(&m.app, &owner, "decide", approve).await.unwrap();

    assert_eq!(place(&m, record).await, pairs(&[("build", "agents")])[0]);
    assert_eq!(
        runs(&m).await,
        pairs(&[
            ("intake", "submitted"),
            ("brief", "submitted"),
            ("build", "queued")
        ])
    );
    let comments = m.forge.list_issue_comments(REPO, 1, None).await.unwrap();
    let [status] = comments.as_slice() else {
        panic!("one status comment on the forge: {comments:?}");
    };
    assert!(
        status.body.contains("Show the rows in the list"),
        "{}",
        status.body
    );
    let mirrored: Vec<String> = sqlx::query_scalar(
        "SELECT c.body FROM mirror_comments c JOIN mirror_items i ON i.id = c.item_id WHERE i.number = 1",
    )
    .fetch_all(&m.app.pool)
    .await
    .unwrap();
    assert_eq!(mirrored, std::slice::from_ref(&status.body));
}
