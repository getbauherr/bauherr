#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::manual_assert_eq
)]

mod common;
mod views_support;

use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use views_support::{Seeded, seed};

fn encoded(value: &Value) -> String {
    value
        .to_string()
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b':' => {
                char::from(byte).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn start() -> Value {
    json!({ "rank": 0, "enteredAt": "1970-01-01T00:00:00.000Z", "id": 0 })
}

fn paths() -> [String; 4] {
    let lane = encoded(&start());
    let inbox = encoded(
        &json!({ "updatedAt": "2100-01-01T00:00:00.000Z", "id": i64::MAX, "blocked": false }),
    );
    [
        "/api/board".to_owned(),
        "/api/inbox".to_owned(),
        format!("/api/board/lanes/intake?cursor={lane}"),
        format!("/api/inbox/more?cursor={inbox}"),
    ]
}

async fn world(pool: PgPool) -> (TestApp, Seeded, String) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let cookie = app.session(world.bauherr).await;
    (app, world, cookie)
}

fn numbers(cards: &Value) -> Vec<i64> {
    cards
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["number"].as_i64().unwrap())
        .collect()
}

#[sqlx::test]
async fn the_board_carries_lanes_stats_holds_capacity_and_the_products(pool: PgPool) {
    let (app, world, cookie) = world(pool).await;
    sqlx::query("UPDATE products SET intake_excluded_labels = $2 WHERE id = $1")
        .bind(world.alpha.product)
        .bind(json!(["bauherr:someday"]))
        .execute(&app.pool)
        .await
        .unwrap();
    let item = views_support::mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        common::REPO,
        views_support::Item::issue(40, "Maybe later"),
    )
    .await;
    sqlx::query("UPDATE mirror_items SET labels = $2 WHERE id = $1")
        .bind(item)
        .bind(json!(["bauherr:someday"]))
        .execute(&app.pool)
        .await
        .unwrap();

    let reply = app.get_as(&cookie, "/api/board").await;
    assert_eq!(reply.status, 200);
    let board = reply.json();
    let mut keys: Vec<&str> = board
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "capacity",
            "forgeHolds",
            "held",
            "lanes",
            "parents",
            "parkedAndHeld",
            "products",
            "relations",
            "someday",
            "stats",
        ]
    );
    assert_eq!(numbers(&board["lanes"]["stages"]["intake"]), [1, 2]);
    assert_eq!(numbers(&board["lanes"]["stages"]["brief"]), [1, 3]);
    assert!(board["lanes"]["totals"].is_null());
    assert!(board["parents"].is_null());
    assert_eq!(
        board["capacity"],
        json!({ "builders": 1, "reviewers": 0, "slots": 2, "busy": 1 })
    );
    assert_eq!(board["products"].as_array().unwrap().len(), 2);
    assert_eq!(board["stats"]["stages"].as_array().unwrap().len(), 6);
    assert_eq!(
        board["someday"],
        json!([{
            "product": world.alpha.product,
            "repo": common::REPO,
            "count": 1,
            "href": format!("https://github.com/{}/issues?q=is:open+label:bauherr:someday", common::REPO),
        }])
    );
    assert_eq!(board["forgeHolds"], json!([]));
}

#[sqlx::test]
async fn a_paused_forge_connection_shows_as_a_forge_hold(pool: PgPool) {
    let (app, world, cookie) = world(pool).await;
    sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
        .bind(world.alpha.connection)
        .bind(json!({ "pausedUntil": "2026-11-19T11:00:00.000Z", "pauseReason": "rate-limit" }))
        .execute(&app.pool)
        .await
        .unwrap();

    let board = app.get_as(&cookie, "/api/board").await.json();
    assert_eq!(board["forgeHolds"].as_array().unwrap().len(), 1);
    assert_eq!(
        board["forgeHolds"][0],
        json!({ "message": "GitHub limit reached, resumes at 11:00 UTC", "until": "2026-11-19T11:00:00.000Z" })
    );
}

#[sqlx::test]
async fn the_board_narrows_by_product_relation_and_group_and_ignores_bad_values(pool: PgPool) {
    let (app, world, cookie) = world(pool).await;

    let product = app
        .get_as(
            &cookie,
            &format!("/api/board?product={}", world.other_product),
        )
        .await
        .json();
    assert_eq!(numbers(&product["lanes"]["stages"]["brief"]), [1]);
    assert_eq!(
        numbers(&product["lanes"]["stages"]["intake"]),
        [] as [i64; 0]
    );

    let blocking = app
        .get_as(&cookie, "/api/board?relation=blocking")
        .await
        .json();
    assert!(!blocking["lanes"]["totals"].is_null());
    assert_eq!(numbers(&blocking["lanes"]["stages"]["build"]), [4]);
    assert_eq!(numbers(&blocking["parkedAndHeld"]["parked"]), [8]);
    assert_eq!(
        numbers(&blocking["parkedAndHeld"]["stages"]["build"]),
        [] as [i64; 0]
    );

    let grouped = app.get_as(&cookie, "/api/board?group=parent").await.json();
    assert!(!grouped["parents"].is_null());

    for query in ["product=abc", "product=0", "relation=nope", "group=other"] {
        let reply = app.get_as(&cookie, &format!("/api/board?{query}")).await;
        assert_eq!(reply.status, 200, "{query}");
        assert_eq!(
            reply.json()["lanes"]["stages"]["intake"]
                .as_array()
                .unwrap()
                .len(),
            2,
            "{query}"
        );
    }
}

#[sqlx::test]
async fn a_lane_continues_after_its_cursor_and_hands_one_on_only_for_a_full_page(pool: PgPool) {
    let (app, _world, cookie) = world(pool).await;
    let cursor = encoded(&start());

    let one = app
        .get_as(
            &cookie,
            &format!("/api/board/lanes/intake?limit=1&cursor={cursor}"),
        )
        .await;
    assert_eq!(one.status, 200);
    let one = one.json();
    assert_eq!(numbers(&one["cards"]), [1]);
    assert_eq!(one["cursor"]["id"], one["cards"][0]["recordId"]);

    let next = encoded(&one["cursor"]);
    let rest = app
        .get_as(
            &cookie,
            &format!("/api/board/lanes/intake?limit=5&cursor={next}"),
        )
        .await
        .json();
    assert_eq!(numbers(&rest["cards"]), [2]);
    assert!(rest["cursor"].is_null());
}

#[sqlx::test]
async fn a_lane_request_that_is_not_well_formed_is_an_empty_not_found(pool: PgPool) {
    let (app, _world, cookie) = world(pool).await;
    let cursor = encoded(&start());
    let cases = [
        format!("/api/board/lanes/done?cursor={cursor}"),
        format!("/api/board/lanes/nowhere?cursor={cursor}"),
        "/api/board/lanes/intake".to_owned(),
        format!("/api/board/lanes/intake?limit=0&cursor={cursor}"),
        format!("/api/board/lanes/intake?limit=1001&cursor={cursor}"),
        "/api/board/lanes/intake?cursor=%7Bnope".to_owned(),
        format!("/api/board/lanes/intake?cursor={cursor}&product=x"),
        format!("/api/board/lanes/intake?cursor={cursor}&relation=x"),
        format!("/api/board/lanes/intake?cursor={cursor}&parent=x"),
        format!(
            "/api/board/lanes/intake?cursor={}",
            encoded(&json!({ "rank": 0, "enteredAt": "soon", "id": 0 }))
        ),
    ];
    for path in cases {
        let reply = app.get_as(&cookie, &path).await;
        assert_eq!(reply.status, 404, "{path}");
        assert_eq!(reply.text(), "", "{path}");
    }
}

#[sqlx::test]
async fn the_inbox_lists_what_waits_for_the_owner_and_pages_on(pool: PgPool) {
    let (app, world, cookie) = world(pool).await;
    let t = world.tickets;

    let inbox = app.get_as(&cookie, "/api/inbox").await;
    assert_eq!(inbox.status, 200);
    let inbox = inbox.json();
    assert_eq!(inbox["you"]["total"], 3);
    let ids: Vec<i64> = inbox["you"]["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["recordId"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [t.brief_card, t.stuck, t.verifying]);
    assert_eq!(inbox["you"]["cards"].as_array().unwrap().len(), 3);

    let first = encoded(
        &json!({ "updatedAt": "2100-01-01T00:00:00.000Z", "id": i64::MAX, "blocked": false }),
    );
    let page = app
        .get_as(&cookie, &format!("/api/inbox/more?limit=1&cursor={first}"))
        .await;
    assert_eq!(page.status, 200);
    let page = page.json();
    assert_eq!(page["cards"].as_array().unwrap().len(), 1);
    assert!(!page["cursor"].is_null());

    let all = app
        .get_as(&cookie, &format!("/api/inbox/more?limit=50&cursor={first}"))
        .await
        .json();
    assert!(
        all["cursor"].is_null(),
        "a page that is not full has no cursor"
    );
    assert!(app.get_as(&cookie, "/api/inbox/more").await.status == 404);
    assert!(
        app.get_as(&cookie, "/api/inbox/more?limit=0&cursor=%7B%7D")
            .await
            .status
            == 404
    );
}

#[sqlx::test]
async fn a_product_owner_has_no_board_and_a_visitor_must_sign_in(pool: PgPool) {
    let (app, world, _cookie) = world(pool).await;
    let owner = app.session(world.product_owner).await;
    for path in &paths() {
        let reply = app.get_as(&owner, path).await;
        assert_eq!(
            (reply.status.as_u16(), reply.text().as_str()),
            (404, ""),
            "{path}"
        );
        let visitor = app.get(path).await;
        assert_eq!(visitor.status, 401, "{path}");
        assert_eq!(visitor.text(), r#"{"error":"Sign in first."}"#);
    }
}

#[sqlx::test]
async fn a_member_never_sees_another_workspace_through_the_cookie(pool: PgPool) {
    let (app, world, cookie) = world(pool).await;
    let hostile = format!("{cookie}; bauherr-ws=beta");
    let board = app.get_as(&hostile, "/api/board").await.json();
    assert_eq!(
        numbers(&board["lanes"]["stages"]["intake"]),
        [1, 2],
        "alpha, not beta"
    );

    let admin = app.session(world.beta.account).await;
    let mut seen = Vec::new();
    for name in ["alpha", "beta"] {
        let board = app
            .get_as(&format!("{admin}; bauherr-ws={name}"), "/api/board")
            .await
            .json();
        seen.push(numbers(&board["lanes"]["stages"]["intake"]).len());
    }
    assert_eq!(seen, [2, 1]);
}

#[sqlx::test]
async fn an_account_without_a_workspace_gets_an_empty_not_found(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_id, cookie) = app.signed_in("lonely@example.com", "bauherr").await;
    for path in &paths() {
        let reply = app.get_as(&cookie, path).await;
        assert_eq!(
            (reply.status.as_u16(), reply.text().as_str()),
            (404, ""),
            "{path}"
        );
    }
}
