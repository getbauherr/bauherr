#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod intake_support;
mod writer_support;

use bauherr_server::intake::load_adoptions;
use chrono::TimeDelta;
use intake_support::{Item, Setup};
use serde_json::json;
use sqlx::PgPool;

type Case = (&'static str, Box<dyn Fn(i32) -> Vec<Item>>);

fn before_connect() -> TimeDelta {
    TimeDelta::days(40)
}

fn pull(number: i32, closes: &[i32]) -> Item {
    Item::pull(number, closes).aged(before_connect())
}

#[sqlx::test]
async fn a_pull_request_opened_before_connecting_becomes_the_ticket_of_its_issue(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([Item::issue(1).aged(before_connect()), pull(2, &[1])])
        .await;
    assert_eq!(setup.enter().await.len(), 1);
    assert_eq!(setup.ticketed().await, [1]);
    let id = setup.id_of(1).await;
    assert_eq!(setup.types(id).await[0], "pull.adopted");
    let source = setup.source_of(1).await;
    assert_eq!(
        (
            source["adopted"].clone(),
            source["backlog"].clone(),
            source["reporter"].clone()
        ),
        (json!({ "pr": 2 }), json!(true), json!("jo"))
    );
    let events = setup.rig.bench.events(id).await;
    let adopted = format!("{:?}", events[0]);
    assert!(adopted.contains("adopted:abc123"), "{adopted}");
    assert!(setup.enter().await.is_empty());
}

#[sqlx::test]
async fn nothing_is_adopted_that_breaks_a_rule(pool: PgPool) {
    let old = |number| Item::issue(number).aged(before_connect());
    let cases: Vec<Case> = vec![
        (
            "opened after connecting",
            Box::new(move |n| {
                vec![
                    Item::issue(n),
                    Item::pull(n + 1, &[n]).aged(TimeDelta::days(1)),
                ]
            }),
        ),
        (
            "draft",
            Box::new(move |n| {
                vec![
                    old(n),
                    Item {
                        draft: true,
                        ..pull(n + 1, &[n])
                    },
                ]
            }),
        ),
        (
            "closed",
            Box::new(move |n| {
                vec![
                    old(n),
                    Item {
                        state: "closed",
                        ..pull(n + 1, &[n])
                    },
                ]
            }),
        ),
        (
            "no head commit",
            Box::new(move |n| {
                vec![
                    old(n),
                    Item {
                        head_sha: None,
                        ..pull(n + 1, &[n])
                    },
                ]
            }),
        ),
        (
            "bot",
            Box::new(move |n| {
                vec![
                    old(n),
                    Item {
                        bot: true,
                        ..pull(n + 1, &[n])
                    },
                ]
            }),
        ),
        (
            "outside author",
            Box::new(move |n| {
                vec![
                    old(n),
                    Item {
                        trusted: false,
                        ..pull(n + 1, &[n])
                    },
                ]
            }),
        ),
        (
            "closes two issues",
            Box::new(move |n| vec![old(n), old(n + 2), pull(n + 1, &[n, n + 2])]),
        ),
        (
            "excluded label",
            Box::new(move |n| vec![old(n).labelled("bauherr:someday"), pull(n + 1, &[n])]),
        ),
        (
            "closed issue",
            Box::new(move |n| {
                vec![
                    Item {
                        state: "closed",
                        ..old(n)
                    },
                    pull(n + 1, &[n]),
                ]
            }),
        ),
    ];
    let setup = Setup::new(pool).await;
    for (index, (_, items)) in cases.iter().enumerate() {
        setup
            .put_all(items(10 * i32::try_from(index).unwrap() + 1))
            .await;
    }
    setup.enter().await;
    let adopted: Vec<i64> = sqlx::query_scalar(
        "SELECT source_number::bigint FROM records WHERE data -> 'source' -> 'adopted' IS NOT NULL",
    )
    .fetch_all(setup.pool())
    .await
    .unwrap();
    let names: Vec<&str> = cases.iter().map(|(name, _)| *name).collect();
    assert!(adopted.is_empty(), "adopted {adopted:?} among {names:?}");
}

#[sqlx::test]
async fn of_two_pull_requests_for_one_issue_the_oldest_wins(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([
            Item::issue(1).aged(before_connect()),
            Item::pull(3, &[1]).aged(TimeDelta::days(35)),
            Item::pull(2, &[1]).aged(TimeDelta::days(45)),
        ])
        .await;
    setup.enter().await;
    assert_eq!(setup.source_of(1).await["adopted"], json!({ "pr": 2 }));
    assert_eq!(setup.ticketed().await, [1]);
}

#[sqlx::test]
async fn nothing_is_adopted_before_the_first_import_finished(pool: PgPool) {
    let setup = Setup::new(pool).await;
    sqlx::query("UPDATE ticket_sources SET imported_at = NULL")
        .execute(setup.pool())
        .await
        .unwrap();
    setup
        .put_all([Item::issue(1).aged(before_connect()), pull(2, &[1])])
        .await;
    assert!(setup.enter().await.is_empty());
    assert!(setup.ticketed().await.is_empty());
}

#[sqlx::test]
async fn an_assigned_issue_is_adopted(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([
            Item {
                assignees: vec!["sam"],
                ..Item::issue(1).aged(before_connect())
            },
            pull(2, &[1]),
        ])
        .await;
    assert_eq!(setup.enter().await.len(), 1);
    assert_eq!(setup.source_of(1).await["adopted"], json!({ "pr": 2 }));
}

#[sqlx::test]
async fn adopting_for_an_observing_product_writes_nothing_to_the_forge(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET state = 'observing' WHERE id = $1")
        .await;
    setup
        .put_all([Item::issue(1).aged(before_connect()), pull(2, &[1])])
        .await;
    setup.enter().await;
    let id = setup.id_of(1).await;
    assert!(setup.rig.bench.write_events(id).await.is_empty());
    assert!(setup.rig.bench.app.forge.calls().is_empty());
}

#[sqlx::test]
async fn the_adoptions_can_be_limited_to_a_workspace_and_a_product(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .put_all([Item::issue(1).aged(before_connect()), pull(2, &[1])])
        .await;
    let workspace = setup.rig.bench.world.workspace;
    let product = setup.product();
    let mut conn = setup.pool().acquire().await.unwrap();
    let mut count = async |workspace, product| {
        load_adoptions(&mut conn, workspace, product)
            .await
            .unwrap()
            .len()
    };
    assert_eq!(count(Some(workspace), Some(product)).await, 1);
    assert_eq!(count(Some(workspace + 1), None).await, 0);
    assert_eq!(count(None, Some(product + 1)).await, 0);
}
