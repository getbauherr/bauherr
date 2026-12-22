#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use bauherr_server::views::ticket_relations::{
    item_of_record, load_ticket_relations, search_tickets,
};
use common::TestApp;
use serde_json::to_value;
use sqlx::PgPool;
use views_support::{relation, seed};

async fn item_of(app: &TestApp, record: i64) -> i64 {
    let workspace = sqlx::query_scalar("SELECT workspace_id FROM records WHERE id = $1")
        .bind(record)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    item_of_record(&app.pool, workspace, record)
        .await
        .unwrap()
        .unwrap()
}

#[sqlx::test]
async fn relations_are_grouped_by_kind_with_the_stage_of_the_other_ticket(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let t = world.tickets;
    let mut conn = app.pool.acquire().await.unwrap();

    let blocker = to_value(
        load_ticket_relations(&mut conn, ws, t.verifying)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(blocker["groups"]["blocked-by"][0]["recordId"], t.building);
    assert_eq!(blocker["groups"]["blocked-by"][0]["stage"], "Build");
    assert_eq!(blocker["groups"]["blocked-by"][0]["open"], true);

    let epic = to_value(
        load_ticket_relations(&mut conn, ws, t.brief_card)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(epic["parts"]["total"], 1);
    assert_eq!(epic["parts"]["done"], 0);
    assert_eq!(epic["parts"]["tickets"][0]["finished"], false);

    let closed = item_of(&app, t.closed).await;
    sqlx::query("UPDATE mirror_items SET state = 'closed' WHERE id = $1")
        .bind(closed)
        .execute(&app.pool)
        .await
        .unwrap();
    let done = item_of(&app, t.done).await;
    relation(
        &app.pool,
        &world.alpha,
        "blocks",
        closed,
        item_of(&app, t.building).await,
    )
    .await;
    relation(
        &app.pool,
        &world.alpha,
        "relates-to",
        done,
        item_of(&app, t.parked).await,
    )
    .await;
    let building = to_value(
        load_ticket_relations(&mut conn, ws, t.building)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let blocked_by = &building["groups"]["blocked-by"][0];
    assert_eq!(
        (blocked_by["stage"].clone(), blocked_by["open"].clone()),
        ("Closed".into(), false.into())
    );
    let related = to_value(
        load_ticket_relations(&mut conn, ws, t.parked)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(related["groups"]["relates-to"][0]["recordId"], t.done);
}

#[sqlx::test]
async fn a_record_of_another_workspace_or_without_an_issue_has_no_relations(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut conn = app.pool.acquire().await.unwrap();
    assert!(
        load_ticket_relations(&mut conn, world.alpha.workspace, world.beta_ticket)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        load_ticket_relations(&mut conn, world.alpha.workspace, 999_999)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        search_tickets(&mut conn, world.alpha.workspace, world.beta_ticket, "")
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn the_search_puts_an_exact_number_first_and_treats_wildcards_literally(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;
    let building = world.tickets.building;
    let mut conn = app.pool.acquire().await.unwrap();

    let hit = search_tickets(&mut conn, ws, building, " #1 ")
        .await
        .unwrap();
    assert_eq!(hit[0].number, 1, "exact before prefix matches");
    assert!(
        hit.iter()
            .all(|c| c.number.to_string().starts_with('1') || c.title.to_lowercase().contains('1'))
    );

    assert!(
        search_tickets(&mut conn, ws, building, "%")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        search_tickets(&mut conn, ws, building, "_")
            .await
            .unwrap()
            .is_empty()
    );
    let upper = search_tickets(&mut conn, ws, building, "FLAKY")
        .await
        .unwrap();
    assert_eq!(upper.len(), 1, "titles match without case");
    let all = search_tickets(&mut conn, ws, building, "").await.unwrap();
    assert!(all.iter().all(|c| c.number != 4));
}
