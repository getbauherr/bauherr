#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use bauherr_core::text::disclosure::DISCLOSURE;
use common::{REPO, TestApp, event};
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{
    HOUR, Item, PNG, RunSpec, Seeded, Spec, ago, attachment, mirror_item, record, run, seed,
};

const LONG: &str =
    "Please put it top left, that is where our paper reports carry the logo. Thanks.";

async fn story(app: &TestApp, world: &Seeded, id: i64) -> Value {
    let cookie = app.session(world.product_owner).await;
    let reply = app
        .get_as(&cookie, &format!("/api/requests/records/{id}"))
        .await;
    assert_eq!(reply.status, 200);
    reply.json()
}

fn kinds(story: &Value) -> Vec<&str> {
    story["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect()
}

fn of_kind<'a>(story: &'a Value, kind: &str) -> Vec<&'a Value> {
    story["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .collect()
}

async fn forge_comment(
    pool: &PgPool,
    world: &Seeded,
    item: i64,
    key: &str,
    who: &str,
    body: &str,
    minutes_ago: i64,
) {
    sqlx::query(
        "INSERT INTO mirror_comments (workspace_id, item_id, forge_id, author, body, forge_created_at) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(world.alpha.workspace)
    .bind(item)
    .bind(key)
    .bind(who)
    .bind(body)
    .bind(ago(minutes_ago))
    .execute(pool)
    .await
    .unwrap();
}

async fn plan_run(
    app: &TestApp,
    world: &Seeded,
    id: i64,
    minutes_ago: i64,
    captions: &[(&str, &[u8])],
) -> i64 {
    let run_id = run(
        &app.pool,
        &world.alpha,
        id,
        RunSpec::new("brief", "builder", "submitted", minutes_ago + 5)
            .span(minutes_ago + 4, minutes_ago),
    )
    .await;
    for (caption, bytes) in captions {
        attachment(
            &app.pool,
            &world.alpha,
            id,
            run_id,
            "mockup",
            caption,
            bytes,
        )
        .await;
    }
    run_id
}

async fn log(
    app: &TestApp,
    world: &Seeded,
    id: i64,
    minutes_ago: i64,
    kind: &str,
    actor: &str,
    data: Value,
) -> i64 {
    event(
        &app.pool,
        world.alpha.workspace,
        id,
        ago(minutes_ago),
        kind,
        actor,
        &data,
    )
    .await
}

#[sqlx::test]
async fn a_request_waiting_for_the_plan_tells_the_plan_comments_and_files_in_time_order(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let id = record(
        &app.pool,
        &world.alpha,
        Spec::new(30, "brief", "owner")
            .criteria(vec![("c1", "open"), ("c2", "open")])
            .card(json!({ "card": "brief", "reason": "approve", "options": [], "seq": 2 })),
    )
    .await;
    let first = plan_run(&app, &world, id, 240, &[("List (wide)", &PNG)]).await;
    let second = plan_run(
        &app,
        &world,
        id,
        120,
        &[("List (wide)", &PNG), ("Page", b"<html>")],
    )
    .await;
    log(
        &app,
        &world,
        id,
        300,
        "intake.accepted",
        "factory",
        json!({}),
    )
    .await;
    log(
        &app,
        &world,
        id,
        240,
        "brief.submitted",
        "factory",
        json!({ "runId": first.to_string() }),
    )
    .await;
    log(
        &app,
        &world,
        id,
        200,
        "brief.approved",
        "owner",
        json!({ "by": "owner" }),
    )
    .await;
    log(
        &app,
        &world,
        id,
        120,
        "brief.submitted",
        "factory",
        json!({ "runId": second.to_string() }),
    )
    .await;

    let item = mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        REPO,
        Item::issue(30, "Logo placement"),
    )
    .await;
    forge_comment(&app.pool, &world, item, "c1", "anna", LONG, 100).await;
    forge_comment(
        &app.pool,
        &world,
        item,
        "c2",
        "bot",
        &format!("{DISCLOSURE}\nRun 7 cost $1."),
        90,
    )
    .await;
    forge_comment(
        &app.pool,
        &world,
        item,
        "c3",
        "sebastian",
        "Agreed, top left.",
        80,
    )
    .await;

    let conversation: i64 = sqlx::query_scalar(
        "INSERT INTO conversations (workspace_id, title, record_id) VALUES ($1, 'Request comments', $2) RETURNING id",
    )
    .bind(ws)
    .bind(id)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let message: i64 = sqlx::query_scalar(
        "INSERT INTO conversation_messages (workspace_id, conversation_id, role, text) VALUES ($1, $2, 'user', 'See the logo') RETURNING id",
    )
    .bind(ws)
    .bind(conversation)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let file: i64 = sqlx::query_scalar(
        "INSERT INTO conversation_files (workspace_id, conversation_id, message_id, name, content_type, byte_size, content) \
         VALUES ($1, $2, $3, 'logo.png', 'image/png', 12, $4) RETURNING id",
    )
    .bind(ws)
    .bind(conversation)
    .bind(message)
    .bind(PNG.as_slice())
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let commented = log(&app, &world, id, 70, "request.commented", "reporter", json!({ "messageId": message, "author": "olaf", "role": "product-owner", "text": "See the logo", "files": 1 })).await;
    log(
        &app,
        &world,
        id,
        60,
        "run.comments.delivered",
        "factory",
        json!({ "runId": "9", "through": commented, "count": 1 }),
    )
    .await;

    let story = story(&app, &world, id).await;
    assert_eq!(story["status"], "brief-needs-approval");
    assert_eq!(
        kinds(&story),
        [
            "sent", "plan", "approved", "plan", "comment", "comment", "comment"
        ]
    );
    let events = story["events"].as_array().unwrap();
    let at: Vec<&str> = events
        .iter()
        .map(|event| event["at"].as_str().unwrap())
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] <= pair[1]), "{at:?}");
    assert_eq!(events[0]["title"], "Request sent");
    assert_eq!(events[0]["who"], "rita");
    assert_eq!(events[0]["text"], "Logo placement");

    let plans = of_kind(&story, "plan");
    assert_eq!(plans[0]["title"], "The plan");
    assert_eq!(plans[0]["lists"], json!([]));
    assert_eq!(plans[0]["text"], "");
    assert_eq!(plans[0]["images"].as_array().unwrap().len(), 1);
    assert_eq!(plans[0]["images"][0]["caption"], "List (wide)");
    assert_eq!(plans[1]["title"], "Plan updated");
    assert_eq!(plans[1]["text"], "Goal of ticket 30");
    assert_eq!(plans[1]["lists"][0]["heading"], "What will be checked");
    assert_eq!(
        plans[1]["lists"][0]["items"],
        json!(["Criterion c1", "Criterion c2"])
    );
    assert_eq!(
        plans[1]["images"].as_array().unwrap().len(),
        1,
        "an html mockup is no picture"
    );
    assert_eq!(of_kind(&story, "approved")[0]["who"], "Bauherr");

    let comments = of_kind(&story, "comment");
    assert_eq!(comments[0]["text"], LONG);
    assert_eq!(comments[0]["who"], "anna");
    assert_eq!(comments[1]["text"], "Agreed, top left.");
    let own = comments[2];
    assert_eq!(own["who"], "olaf");
    assert_eq!(own["text"], "See the logo");
    assert_eq!(own["files"][0]["name"], "logo.png");
    assert_eq!(own["files"][0]["image"], true);
    assert_eq!(
        own["files"][0]["url"],
        format!("/api/conversations/{conversation}/files/{file}")
    );
    assert!(own["seen"].is_string());
    assert!(comments[0]["seen"].is_null());

    assert_eq!(story["about"]["type"], "Problem");
    assert_eq!(story["about"]["by"], "rita");
    assert_eq!(story["about"]["product"], "p");
    assert_eq!(story["links"]["issue"], "https://forge.test/acme/app/30");
    assert!(story["links"]["staging"].is_null());
    assert!(story["live"].is_null());
    let text = story.to_string();
    assert!(!text.contains("Run 7") && !text.contains("\"cost\"") && !text.contains("patchId"));
}

#[sqlx::test]
async fn a_request_ready_to_try_shows_before_and_after_and_what_was_checked(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = record(
        &app.pool,
        &world.alpha,
        Spec::new(31, "verify", "owner")
            .criteria(vec![("c1", "met"), ("c2", "open")])
            .card(json!({ "card": "result", "reason": "ready", "options": [], "seq": 1 })),
    )
    .await;
    sqlx::query("UPDATE records SET data = jsonb_set(data, '{visible}', 'true') WHERE id = $1")
        .bind(id)
        .execute(&app.pool)
        .await
        .unwrap();
    let plan = plan_run(&app, &world, id, 240, &[("List (wide)", &PNG)]).await;
    let mut shots = Vec::new();
    for (kind, minutes) in [("before", 100), ("after", 90)] {
        let shot: i64 = sqlx::query_scalar(
            "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type, byte_size, \
               content, token_hash, lease_hash, expires_at, screen, width, proof_sha) \
             VALUES ($1, $2, $3, 'verify', $4, 'List', 'image/png', 12, $5, $6, 'lease', $7, 'List', 1280, 'abc123') RETURNING id",
        )
        .bind(world.alpha.workspace)
        .bind(id)
        .bind(plan)
        .bind(kind)
        .bind(PNG.as_slice())
        .bind(format!("shot-{kind}"))
        .bind(ago(-HOUR))
        .fetch_one(&app.pool)
        .await
        .unwrap();
        shots.push((minutes, shot));
    }
    log(
        &app,
        &world,
        id,
        300,
        "intake.accepted",
        "factory",
        json!({}),
    )
    .await;
    log(
        &app,
        &world,
        id,
        240,
        "brief.submitted",
        "factory",
        json!({ "runId": plan.to_string() }),
    )
    .await;
    log(
        &app,
        &world,
        id,
        200,
        "verify.passed",
        "factory",
        json!({ "runId": "0", "patchId": "p", "headSha": "h" }),
    )
    .await;
    log(
        &app,
        &world,
        id,
        50,
        "verify.passed",
        "factory",
        json!({ "runId": "1", "patchId": "p", "headSha": "h" }),
    )
    .await;

    let story = story(&app, &world, id).await;
    assert_eq!(story["status"], "result-ready");
    let ready = of_kind(&story, "ready");
    assert_eq!(ready.len(), 2);
    assert_eq!(ready[0]["images"], json!([]));
    assert_eq!(ready[0]["lists"], json!([]));
    let latest = ready[1];
    assert_eq!(latest["title"], "Ready to try");
    assert_eq!(
        latest["images"],
        json!([
            { "id": shots[0].1, "caption": "Before: List, 1280 px" },
            { "id": shots[1].1, "caption": "After: List, 1280 px" }
        ])
    );
    assert_eq!(latest["lists"][0]["heading"], "What was checked");
    assert_eq!(
        latest["lists"][0]["items"],
        json!(["✓ Criterion c1", "– Criterion c2"])
    );
}

#[sqlx::test]
async fn a_request_is_live_in_the_version_that_published_it(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = record(&app.pool, &world.alpha, Spec::new(32, "done", "nobody")).await;
    let other = record(&app.pool, &world.alpha, Spec::new(33, "done", "nobody")).await;
    log(
        &app,
        &world,
        id,
        300,
        "intake.accepted",
        "factory",
        json!({}),
    )
    .await;
    log(&app, &world, id, 100, "result.accepted", "owner", json!({})).await;

    let release = |version: &'static str,
                   state: &'static str,
                   publish: &'static str,
                   tickets: Vec<i64>| {
        let steps = json!([
            { "id": "tag", "status": "done", "link": null, "detail": null, "at": null },
            { "id": "publish", "status": publish, "link": format!("https://forge/releases/{version}"), "detail": null,
              "at": (publish == "done").then_some("2026-11-19T09:00:00.000Z") }
        ]);
        let refs: Vec<Value> = tickets
            .iter()
            .map(|r| json!({ "recordId": r, "number": r }))
            .collect();
        let (pool, ws, product) = (app.pool.clone(), world.alpha.workspace, world.alpha.product);
        async move {
            sqlx::query(
                "INSERT INTO product_releases (workspace_id, product_id, version, sha, state, steps, tickets) \
                 VALUES ($1, $2, $3, 'abc', $4, $5, $6)",
            )
            .bind(ws)
            .bind(product)
            .bind(version)
            .bind(state)
            .bind(steps)
            .bind(Value::Array(refs))
            .execute(&pool)
            .await
            .unwrap();
        }
    };

    release("v0.1.0", "abandoned", "todo", vec![id]).await;
    let before = story(&app, &world, id).await;
    assert!(before["live"].is_null());
    assert!(of_kind(&before, "live").is_empty());

    release("v0.2.0", "running", "done", vec![id]).await;
    let after = story(&app, &world, id).await;
    assert_eq!(after["live"]["version"], "v0.2.0");
    assert_eq!(after["live"]["notes"], "https://forge/releases/v0.2.0");
    assert_eq!(after["live"]["at"], "2026-11-19T09:00:00.000Z");
    let live = of_kind(&after, "live");
    assert_eq!(live[0]["title"], "Live in v0.2.0");
    assert_eq!(live[0]["files"][0]["url"], "https://forge/releases/v0.2.0");
    assert_eq!(kinds(&after).last(), Some(&"live"));

    let not_released = story(&app, &world, other).await;
    assert!(not_released["live"].is_null());
}
