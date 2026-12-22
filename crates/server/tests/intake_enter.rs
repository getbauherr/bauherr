#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod intake_support;
mod writer_support;

use bauherr_core::intake::Action;
use bauherr_server::intake::{classified_all, held_items};
use chrono::TimeDelta;
use intake_support::{Item, Setup, now};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test]
async fn a_trusted_issue_enters_once_however_often_the_sweep_runs(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::issue(1)).await;
    let first = setup.enter().await;
    let second = setup.enter().await;
    assert_eq!((first.len(), second.len()), (1, 0));
    assert_eq!(setup.ticketed().await, [1]);
    let id = setup.id_of(1).await;
    assert_eq!(setup.rig.view(id).await.stage, "intake");
    assert_eq!(setup.rig.run_statuses(id).await, ["queued"]);
}

#[sqlx::test]
async fn skipped_issues_get_no_ticket(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let closed = Item {
        state: "closed",
        ..Item::issue(1)
    };
    let gone = Item {
        gone: true,
        ..Item::issue(2)
    };
    let bot = Item {
        bot: true,
        ..Item::issue(3)
    };
    let assigned = Item {
        assignees: vec!["kim"],
        ..Item::issue(4)
    };
    let excluded = Item::issue(5).labelled("bauherr:someday");
    let pull = Item::pull(6, &[]);
    setup
        .put_all([closed, gone, bot, assigned, excluded, pull, Item::issue(7)])
        .await;
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [7]);
}

#[sqlx::test]
async fn an_excluded_issue_enters_once_the_label_is_gone(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::issue(1).labelled("bauherr:someday")).await;
    setup.enter().await;
    assert!(setup.ticketed().await.is_empty());
    sqlx::query("UPDATE mirror_items SET labels = '[]'")
        .execute(setup.pool())
        .await
        .unwrap();
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1]);
}

#[sqlx::test]
async fn an_outside_issue_waits_for_the_label(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::outsider(1, "sam")).await;
    setup.enter().await;
    assert!(setup.ticketed().await.is_empty());
    let mut conn = setup.pool().acquire().await.unwrap();
    let held = held_items(&mut conn, setup.product(), now()).await.unwrap();
    drop(conn);
    assert_eq!(
        held.iter()
            .map(|held| (held.number, held.author.as_str(), held.reason))
            .collect::<Vec<_>>(),
        [(1, "sam", "outside-author")]
    );
    sqlx::query("UPDATE mirror_items SET labels = '[\"bauherr:intake\"]'")
        .execute(setup.pool())
        .await
        .unwrap();
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1]);
    let mut conn = setup.pool().acquire().await.unwrap();
    assert!(
        held_items(&mut conn, setup.product(), now())
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn an_entered_ticket_is_left_alone_when_the_excluding_label_comes_later(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::issue(1)).await;
    setup.enter().await;
    sqlx::query("UPDATE mirror_items SET labels = '[\"bauherr:someday\"]'")
        .execute(setup.pool())
        .await
        .unwrap();
    assert!(setup.enter().await.is_empty());
    assert_eq!(setup.ticketed().await, [1]);
}

#[sqlx::test]
async fn entering_for_an_observing_product_writes_nothing_to_the_forge(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET state = 'observing' WHERE id = $1")
        .await;
    setup.put(Item::issue(1)).await;
    setup.enter().await;
    let id = setup.id_of(1).await;
    assert!(setup.rig.bench.write_events(id).await.is_empty());
    assert!(setup.rig.bench.app.forge.calls().is_empty());
}

#[sqlx::test]
async fn a_new_ticket_records_who_reported_it_and_whether_it_is_backlog(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([
            Item::issue(1).aged(TimeDelta::days(60)),
            Item::outsider(2, "sam")
                .labelled("bauherr:intake")
                .aged(TimeDelta::days(1)),
        ])
        .await;
    setup.enter().await;
    let backlog = setup.source_of(1).await;
    let outside = setup.source_of(2).await;
    assert_eq!(
        (
            backlog["backlog"].clone(),
            backlog["external"].clone(),
            backlog["reporter"].clone()
        ),
        (json!(true), json!(false), json!("jo"))
    );
    assert_eq!(
        (
            outside["backlog"].clone(),
            outside["external"].clone(),
            outside["reporter"].clone()
        ),
        (json!(false), json!(true), json!("sam"))
    );
    assert_eq!(backlog["forge"], "github");
    assert_eq!(backlog["number"], 1);
}

#[sqlx::test]
async fn nothing_is_backlog_before_the_product_connected(pool: PgPool) {
    let setup = Setup::new(pool).await;
    sqlx::query("UPDATE products SET connected_at = NULL")
        .execute(setup.pool())
        .await
        .unwrap();
    setup.put(Item::issue(1).aged(TimeDelta::days(60))).await;
    setup.enter().await;
    assert_eq!(setup.source_of(1).await["backlog"], json!(false));
}

#[sqlx::test]
async fn an_outside_author_gets_a_daily_budget(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET outside_issues_per_day = 2 WHERE id = $1")
        .await;
    let outside = |number| Item::outsider(number, "sam").labelled("bauherr:intake");
    setup
        .put_all([
            outside(1),
            outside(2),
            outside(3),
            Item::outsider(4, "kim").labelled("bauherr:intake"),
        ])
        .await;
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1, 2, 4]);
    let mut conn = setup.pool().acquire().await.unwrap();
    let held = held_items(&mut conn, setup.product(), now()).await.unwrap();
    assert_eq!(
        held.iter()
            .map(|held| (held.number, held.reason))
            .collect::<Vec<_>>(),
        [(3, "budget")]
    );
}

#[sqlx::test]
async fn only_the_last_24_hours_count_against_the_budget(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET outside_issues_per_day = 1 WHERE id = $1")
        .await;
    let outside = |number| Item::outsider(number, "sam").labelled("bauherr:intake");
    setup.put_all([outside(1), outside(2)]).await;
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1]);
    sqlx::query("UPDATE records SET created_at = $1")
        .bind(now() - TimeDelta::hours(25))
        .execute(setup.pool())
        .await
        .unwrap();
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1, 2]);
}

#[sqlx::test]
async fn trusted_authors_do_not_use_the_budget(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET outside_issues_per_day = 0 WHERE id = $1")
        .await;
    setup.put_all([Item::issue(1), Item::issue(2)]).await;
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1, 2]);
}

#[sqlx::test]
async fn nothing_enters_before_the_first_import_finished(pool: PgPool) {
    let setup = Setup::new(pool).await;
    sqlx::query("UPDATE ticket_sources SET imported_at = NULL")
        .execute(setup.pool())
        .await
        .unwrap();
    setup.put(Item::issue(1)).await;
    assert!(setup.enter().await.is_empty());
    sqlx::query("UPDATE ticket_sources SET imported_at = now()")
        .execute(setup.pool())
        .await
        .unwrap();
    setup.enter().await;
    assert_eq!(setup.ticketed().await, [1]);
}

#[sqlx::test]
async fn an_issue_the_factory_asked_for_skips_the_intake_model(pool: PgPool) {
    let setup = Setup::new(pool).await;
    sqlx::query("INSERT INTO instance_state (key, value) VALUES ($1, $2)")
        .bind(format!("readiness-tickets:{}", setup.product()))
        .bind(json!({ "tests": "1" }))
        .execute(setup.pool())
        .await
        .unwrap();
    setup.put(Item::outsider(1, "factory-bot")).await;
    setup.enter().await;
    let id = setup.id_of(1).await;
    assert_eq!(setup.types(id).await[0], "intake.accepted");
    let source = setup.source_of(1).await;
    assert_eq!(
        (source["readiness"].clone(), source["external"].clone()),
        (json!("tests"), json!(false))
    );
}

#[sqlx::test]
async fn classify_gives_every_open_issue_its_decision_in_order(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([
            Item::issue(1).aged(TimeDelta::hours(3)),
            Item::outsider(2, "sam").aged(TimeDelta::hours(2)),
            Item::issue(3)
                .labelled("bauherr:someday")
                .aged(TimeDelta::hours(1)),
        ])
        .await;
    let mut conn = setup.pool().acquire().await.unwrap();
    let all = classified_all(&mut conn, now()).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|c| (c.candidate.number, c.selection.action, c.selection.reason))
            .collect::<Vec<_>>(),
        [
            (1, Action::Enter, "trusted-author"),
            (2, Action::Hold, "outside-author"),
            (3, Action::Skip, "excluded-label"),
        ]
    );
}
