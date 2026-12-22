#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use bauherr_core::lifecycle::Role;
use bauherr_server::attachments::image::AttachmentType;
use bauherr_server::views::attachments::{
    load_mockups, load_run_attachments, load_run_mockups, read_image,
};
use bauherr_server::views::time_load::{done_tickets, load_tickets};
use chrono::{DateTime, Utc};
use common::{NOW, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{
    DAY, HOUR, PNG, RunSpec, Spec, ago, attachment, ev_with, happy_path, record, run, seed,
};

fn now() -> DateTime<Utc> {
    at(NOW)
}

#[sqlx::test]
async fn mockups_come_from_the_latest_submitted_brief_run_one_per_caption(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = world.tickets.brief_card;
    let first = load_mockups(&app.pool, id).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(
        (
            first[0].id,
            first[0].caption.as_str(),
            first[0].screen.as_str(),
            first[0].bytes,
            first[0].html
        ),
        (
            world.mockup,
            "List (wide)",
            "List",
            i64::try_from(PNG.len()).unwrap(),
            false
        )
    );

    let newer = run(
        &app.pool,
        &world.alpha,
        id,
        RunSpec::new("brief", "builder", "submitted", HOUR),
    )
    .await;
    let page = b"<!doctype html><title>x</title>";
    let list = attachment(
        &app.pool,
        &world.alpha,
        id,
        newer,
        "mockup",
        "List (wide)",
        &PNG,
    )
    .await;
    let detail = attachment(
        &app.pool,
        &world.alpha,
        id,
        newer,
        "mockup",
        "Detail (narrow)",
        page,
    )
    .await;
    let shot = attachment(
        &app.pool,
        &world.alpha,
        id,
        newer,
        "screenshot",
        "Shot",
        &PNG,
    )
    .await;
    sqlx::query(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type, \
           token_hash, lease_hash, expires_at) \
         VALUES ($1, $2, $3, 'brief', 'mockup', 'Pending', 'image/png', 'pending', 'l', now())",
    )
    .bind(world.alpha.workspace)
    .bind(id)
    .bind(newer)
    .execute(&app.pool)
    .await
    .unwrap();

    let latest = load_mockups(&app.pool, id).await.unwrap();
    let seen: Vec<_> = latest
        .iter()
        .map(|m| (m.id, m.screen.as_str(), m.html))
        .collect();
    assert_eq!(
        seen,
        [(list, "List", false), (detail, "Detail", true)],
        "newest run only, no pending upload"
    );

    let of_run = load_run_mockups(&app.pool, newer).await.unwrap();
    assert_eq!(
        of_run.iter().map(|m| m.id).collect::<Vec<_>>(),
        [list, detail]
    );
    let all = load_run_attachments(&app.pool, newer).await.unwrap();
    assert_eq!(
        all.iter().map(|m| m.id).collect::<Vec<_>>(),
        [list, detail, shot]
    );
}

#[sqlx::test]
async fn an_image_is_read_with_its_owner_and_the_type_of_its_bytes(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = world.tickets.brief_card;

    let image = read_image(&app.pool, world.mockup).await.unwrap().unwrap();
    assert_eq!(
        (
            image.workspace,
            image.product,
            image.record,
            image.content_type
        ),
        (
            world.alpha.workspace,
            world.alpha.product,
            id,
            AttachmentType::Png
        )
    );
    assert_eq!(image.bytes, PNG);

    let html = attachment(
        &app.pool,
        &world.alpha,
        id,
        world.brief_run,
        "mockup",
        "Page",
        b"<html><body>x",
    )
    .await;
    assert_eq!(
        read_image(&app.pool, html)
            .await
            .unwrap()
            .unwrap()
            .content_type,
        AttachmentType::Html
    );
    let text = attachment(
        &app.pool,
        &world.alpha,
        id,
        world.brief_run,
        "mockup",
        "Text",
        b"plain text",
    )
    .await;
    assert_eq!(
        read_image(&app.pool, text).await.unwrap(),
        None,
        "bytes of an unknown type"
    );
    sqlx::query("UPDATE attachments SET content = NULL WHERE id = $1")
        .bind(world.mockup)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        read_image(&app.pool, world.mockup).await.unwrap(),
        None,
        "no content yet"
    );
    assert_eq!(read_image(&app.pool, 987_654).await.unwrap(), None);
}

#[sqlx::test]
async fn loading_tickets_gives_time_and_the_gateway_cost_of_each_run(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();

    assert_eq!(load_tickets(&mut conn, &[], now()).await.unwrap().len(), 0);
    let loaded = load_tickets(&mut conn, &[world.tickets.done, 987_654], now())
        .await
        .unwrap();
    assert_eq!(loaded.len(), 1, "an id that names no record is left out");
    let done = &loaded[0];
    assert_eq!(
        (
            done.record_id,
            done.product_id,
            done.number,
            done.title.as_str()
        ),
        (
            world.tickets.done,
            world.alpha.product,
            6,
            "Rename the export button"
        )
    );
    assert_eq!(
        done.time.done_at.as_deref(),
        Some("2026-11-19T08:00:00.000Z")
    );
    assert!(!done.time.closed);
    assert_eq!(done.time.seconds, 205.0 * 60.0);
    let costs: Vec<_> = done
        .runs
        .iter()
        .map(|r| (r.cost_usd, r.claimed, r.seconds))
        .collect();
    assert_eq!(
        costs,
        [
            (Some(0.5), true, 240.0),
            (Some(1.0), true, 720.0),
            (Some(2.0), true, 3600.0),
            (None, true, 600.0)
        ],
        "micro-USD become USD; a run with no measured cost has none"
    );
    assert_eq!(done.runs[3].role, Role::Reviewer);

    let untitled = load_tickets(&mut conn, &[world.tickets.old_closed], now())
        .await
        .unwrap();
    assert_eq!(untitled[0].title, "#10", "no mirror issue: the number");
    let waiting = load_tickets(&mut conn, &[world.tickets.verifying], now())
        .await
        .unwrap();
    assert!(!waiting[0].runs[0].claimed);
    assert_eq!(waiting[0].runs[0].seconds, 0.0);
}

#[sqlx::test]
async fn a_stored_event_that_does_not_parse_fails_the_load_with_its_name(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = world.tickets.building;
    let event = common::event(
        &app.pool,
        world.alpha.workspace,
        id,
        ago(HOUR),
        "bogus.event",
        "factory",
        &json!({}),
    )
    .await;
    let mut conn = app.pool.acquire().await.unwrap();
    let error = load_tickets(&mut conn, &[id], now()).await.unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with(&format!("Event {event} of record {id} does not parse")),
        "{error}"
    );
}

#[sqlx::test]
async fn done_tickets_are_the_ones_accepted_in_range_and_still_accepted(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let old = record(
        &app.pool,
        &world.alpha,
        Spec::new(20, "done", "nobody")
            .created(4 * DAY)
            .events(happy_path(3 * DAY)),
    )
    .await;
    let mut sent_back = happy_path(2 * HOUR);
    sent_back.push(ev_with(60, "result.sent-back", json!({ "note": "no" })));
    record(
        &app.pool,
        &world.alpha,
        Spec::new(21, "build", "agents")
            .created(DAY)
            .events(sent_back),
    )
    .await;
    record(
        &app.pool,
        &world.beta,
        Spec::new(5, "done", "nobody")
            .created(DAY)
            .events(happy_path(2 * HOUR)),
    )
    .await;
    let mut conn = app.pool.acquire().await.unwrap();
    let ids = |tickets: Vec<bauherr_core::views::cost_view::TicketData>| -> Vec<i64> {
        tickets.iter().map(|t| t.record_id).collect()
    };

    let week = done_tickets(&mut conn, world.alpha.workspace, None, now(), 7)
        .await
        .unwrap();
    assert_eq!(
        ids(week),
        [world.tickets.done, old],
        "the sent-back ticket and the other Workspace are not done"
    );
    let two_days = done_tickets(&mut conn, world.alpha.workspace, None, now(), 2)
        .await
        .unwrap();
    assert_eq!(ids(two_days), [world.tickets.done]);
    let other = done_tickets(
        &mut conn,
        world.alpha.workspace,
        Some(world.other_product),
        now(),
        7,
    )
    .await
    .unwrap();
    assert_eq!(other.len(), 0);
}
