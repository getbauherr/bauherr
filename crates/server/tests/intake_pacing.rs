#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod intake_support;
mod writer_support;

use bauherr_core::events::Stage;
use bauherr_server::intake::{parked_near, resume_parked, start_refusal};
use bauherr_server::store::records::read_record;
use chrono::TimeDelta;
use engine_support::{BUILDER, brief, choose, intake};
use intake_support::{Item, Setup};
use sqlx::PgPool;

const WAITING: &str = "5 Brief cards of backlog tickets wait on the owner (limit 5)";

fn old(number: i32) -> Item {
    Item::issue(number).aged(TimeDelta::days(60))
}

/// Enters the issue, lets its intake accept and leaves its Brief run claimed (or parked).
async fn to_brief(setup: &Setup, item: Item) -> i64 {
    let number = item.number;
    setup.put(item).await;
    setup.enter().await;
    let id = setup.id_of(number).await;
    setup.rig.accepted(id, BUILDER, &intake()).await;
    sqlx::query(
        "UPDATE stage_runs SET status = 'claimed' WHERE record_id = $1 AND stage = 'brief'",
    )
    .bind(id)
    .execute(setup.pool())
    .await
    .unwrap();
    id
}

async fn refusal(setup: &Setup, id: i64) -> Option<String> {
    let stored = read_record(setup.pool(), id).await.unwrap();
    let mut conn = setup.pool().acquire().await.unwrap();
    start_refusal(&mut conn, &stored, Stage::Brief)
        .await
        .unwrap()
}

#[sqlx::test]
async fn the_sixth_backlog_brief_waits_for_the_owner(pool: PgPool) {
    let setup = Setup::new(pool).await;
    for number in 1..=5 {
        let id = to_brief(&setup, old(number)).await;
        assert_eq!(setup.rig.view(id).await.parked, None);
    }
    let sixth = to_brief(&setup, old(6)).await;
    let view = setup.rig.view(sixth).await;
    assert_eq!(view.parked.as_deref(), Some(WAITING));
    assert_eq!(setup.rig.run_statuses(sixth).await, ["submitted"]);
}

#[sqlx::test]
async fn a_ticket_that_is_not_backlog_never_waits(pool: PgPool) {
    let setup = Setup::new(pool).await;
    for number in 1..=5 {
        to_brief(&setup, old(number)).await;
    }
    let fresh = to_brief(&setup, Item::issue(6)).await;
    assert_eq!(setup.rig.view(fresh).await.parked, None);
    assert_eq!(refusal(&setup, fresh).await, None);
}

#[sqlx::test]
async fn the_limit_is_a_setting_of_the_product(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 1 WHERE id = $1")
        .await;
    to_brief(&setup, old(1)).await;
    let second = to_brief(&setup, old(2)).await;
    assert_eq!(
        setup.rig.view(second).await.parked.as_deref(),
        Some("1 Brief cards of backlog tickets wait on the owner (limit 1)")
    );
}

#[sqlx::test]
async fn a_shown_brief_card_takes_a_slot_without_a_run(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 1 WHERE id = $1")
        .await;
    let first = to_brief(&setup, old(1)).await;
    sqlx::query(
        "UPDATE stage_runs SET status = 'submitted' WHERE record_id = $1 AND stage = 'brief'",
    )
    .bind(first)
    .execute(setup.pool())
    .await
    .unwrap();
    let probe = setup.rig.bench.record(9).await.id;
    sqlx::query(
        "UPDATE records SET data = jsonb_set(data, '{source,backlog}', 'true') WHERE id = $1",
    )
    .bind(probe)
    .execute(setup.pool())
    .await
    .unwrap();
    assert_eq!(refusal(&setup, probe).await, None);
    sqlx::query("UPDATE records SET card = '{\"card\":\"brief\"}'::jsonb WHERE id = $1")
        .bind(first)
        .execute(setup.pool())
        .await
        .unwrap();
    let refused = refusal(&setup, probe).await;
    assert_eq!(
        refused.as_deref(),
        Some("1 Brief cards of backlog tickets wait on the owner (limit 1)")
    );
}

#[sqlx::test]
async fn resuming_wakes_the_lowest_ranked_parked_ticket_of_a_product(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 1 WHERE id = $1")
        .await;
    let first = to_brief(&setup, old(1)).await;
    let second = to_brief(&setup, old(2)).await;
    let third = to_brief(&setup, old(3)).await;
    for (id, rank) in [(second, 5.0), (third, 2.0)] {
        sqlx::query("UPDATE records SET rank = $2 WHERE id = $1")
            .bind(id)
            .bind(rank)
            .execute(setup.pool())
            .await
            .unwrap();
    }
    let mut conn = setup.pool().acquire().await.unwrap();
    assert_eq!(parked_near(&mut conn, first).await.unwrap(), [third]);
    drop(conn);
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 3 WHERE id = $1")
        .await;
    resume_parked(setup.pool(), &setup.rig.engine)
        .await
        .unwrap();
    assert_eq!(setup.rig.view(third).await.parked, None);
    assert_eq!(setup.rig.run_statuses(third).await, ["submitted", "queued"]);
    assert!(setup.rig.view(second).await.parked.is_some());
    resume_parked(setup.pool(), &setup.rig.engine)
        .await
        .unwrap();
    assert_eq!(setup.rig.view(second).await.parked, None);
}

#[sqlx::test]
async fn deciding_a_backlog_brief_card_wakes_the_parked_ticket(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 1 WHERE id = $1")
        .await;
    setup.put(old(1)).await;
    setup.put(old(2)).await;
    setup.enter().await;
    let (first, second) = (setup.id_of(1).await, setup.id_of(2).await);
    setup.rig.accepted(first, BUILDER, &intake()).await;
    setup.rig.accepted(second, BUILDER, &intake()).await;
    setup.rig.accepted(first, BUILDER, &brief(false)).await;
    assert!(setup.rig.view(second).await.parked.is_some());
    setup
        .rig
        .decide(first, choose("brief", "approve"))
        .await
        .unwrap();
    assert_eq!(setup.rig.view(second).await.parked, None);
    assert_eq!(
        setup.rig.run_statuses(second).await,
        ["submitted", "queued"]
    );
}
