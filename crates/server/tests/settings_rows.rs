#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod gateway_support;

use bauherr_server::settings::Error;
use bauherr_server::settings::audit::{WORKSPACE_DELETE, load_audit, touch};
use bauherr_server::settings::guards::{
    NOT_IN_WORKSPACE, Owned, assert_in_workspace, assert_no_tickets, blocked_by_connection,
    blocked_by_product,
};
use bauherr_server::settings::remove::{Target, remove};
use bauherr_server::settings::views::{
    load_assignable, load_connections, load_health, load_products,
};
use common::{NOW, account, at, connection, product, repository, ticket_source, workspace};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
async fn tickets(pool: &PgPool, workspace: i64, product: i64) {
    sqlx::query(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on, data)
         VALUES ($1, $2, 'github', 'acme/app', 1, 'intake', 'owner', '{}')",
    )
    .bind(workspace)
    .bind(product)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn guards_check_ownership_and_references(pool: PgPool) {
    let (a, b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    let (pa, pb) = (product(&pool, a, "pa").await, product(&pool, b, "pb").await);
    let ca = connection(&pool, a, "github").await;
    let repo = repository(&pool, a, pa, "acme/app").await;
    let source = ticket_source(&pool, a, pa, ca, "acme/app").await;

    for (owned, ids, workspace, ok) in [
        (Owned::Products, vec![pa, pa], a, true),
        (Owned::Products, vec![pa, pb], a, false),
        (Owned::Products, vec![pb], a, false),
        (Owned::Products, vec![], a, true),
        (Owned::Connections, vec![ca], a, true),
        (Owned::Connections, vec![ca], b, false),
        (Owned::Repositories, vec![repo], a, true),
        (Owned::TicketSources, vec![source], b, false),
    ] {
        let got = assert_in_workspace(&pool, owned, &ids, workspace).await;
        match (ok, got) {
            (true, Ok(())) => {}
            (false, Err(e)) => assert_eq!(e.to_string(), NOT_IN_WORKSPACE),
            (ok, got) => panic!("{owned:?} {ids:?}: expected ok={ok}, got {got:?}"),
        }
    }

    assert_eq!(
        blocked_by_product(&pool, pa).await.unwrap(),
        "1 repositories, 1 ticket sources"
    );
    assert_eq!(blocked_by_product(&pool, pb).await.unwrap(), "");
    assert_eq!(
        blocked_by_connection(&pool, ca).await.unwrap(),
        "1 ticket sources"
    );
    assert!(assert_no_tickets(&pool, pa).await.is_ok());
    tickets(&pool, a, pa).await;
    assert_eq!(
        assert_no_tickets(&pool, pa).await.unwrap_err().to_string(),
        "This Product has 1 ticket and cannot be deleted."
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn removing_follows_the_guards_of_each_kind(pool: PgPool) {
    let (a, b) = (workspace(&pool, "a").await, workspace(&pool, "b").await);
    let admin = account(&pool, "one@x.test", "admin").await;
    let other = account(&pool, "two@x.test", "bauherr").await;
    let pa = product(&pool, a, "pa").await;
    let pb = product(&pool, b, "pb").await;
    let c = connection(&pool, a, "github").await;
    let repo = repository(&pool, a, pa, "acme/app").await;
    let source = ticket_source(&pool, a, pa, c, "acme/app").await;
    let mut conn = pool.acquire().await.unwrap();
    let conn: &mut PgConnection = &mut conn;

    assert_eq!(Target::parse("bauherren").unwrap(), Target::Account);
    assert_eq!(
        Target::parse("x").unwrap_err().to_string(),
        "Unknown collection."
    );

    let refused = |r: Result<(), Error>| r.unwrap_err().to_string();
    assert_eq!(
        refused(remove(conn, a, admin, Target::Account, admin).await),
        "You cannot remove yourself."
    );
    assert_eq!(
        refused(remove(conn, a, other, Target::Account, admin).await),
        "Add another Admin first"
    );
    assert_eq!(
        refused(remove(conn, a, admin, Target::Product, pb).await),
        NOT_IN_WORKSPACE
    );
    assert_eq!(
        refused(remove(conn, a, admin, Target::Repository, repo + 100).await),
        NOT_IN_WORKSPACE
    );
    assert_eq!(
        refused(remove(conn, a, admin, Target::Product, pa).await),
        "Still referenced by 1 repositories, 1 ticket sources."
    );
    remove(conn, a, admin, Target::TicketSource, source)
        .await
        .unwrap();
    remove(conn, a, admin, Target::Repository, repo)
        .await
        .unwrap();
    tickets(&pool, a, pa).await;
    assert_eq!(
        refused(remove(conn, a, admin, Target::Product, pa).await),
        "This Product has 1 ticket and cannot be deleted."
    );
    sqlx::query("DELETE FROM records")
        .execute(&pool)
        .await
        .unwrap();
    remove(conn, a, admin, Target::Product, pa).await.unwrap();
    remove(conn, a, other, Target::Account, admin)
        .await
        .unwrap_err();
    let second = account(&pool, "three@x.test", "admin").await;
    remove(conn, a, other, Target::Account, admin)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts WHERE id = $1")
        .bind(admin)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((left, second > 0), (0, true));
}

#[sqlx::test(migrations = "./migrations")]
async fn audit_rows_filter_by_every_word_of_the_actor(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let other = workspace(&pool, "b").await;
    for (workspace, actor, minutes) in [
        (ws, "Ann Lee <ann@x.test>", 0),
        (ws, "Bob_100%", 1),
        (ws, "system", 2),
        (other, "ann", 3),
    ] {
        touch(
            &pool,
            Some(workspace),
            WORKSPACE_DELETE,
            actor,
            at(NOW) + chrono::TimeDelta::minutes(minutes),
            &json!({}),
        )
        .await
        .unwrap();
    }
    let actors = |rows: Vec<bauherr_server::settings::audit::AuditRow>| {
        rows.into_iter().map(|r| r.actor).collect::<Vec<_>>()
    };
    assert_eq!(
        actors(load_audit(&pool, ws, None).await.unwrap()),
        ["system", "Bob_100%", "Ann Lee <ann@x.test>"]
    );
    assert_eq!(
        actors(load_audit(&pool, ws, Some("ANN lee")).await.unwrap()),
        ["Ann Lee <ann@x.test>"]
    );
    assert_eq!(
        actors(load_audit(&pool, ws, Some("_100%")).await.unwrap()),
        ["Bob_100%"]
    );
    assert_eq!(load_audit(&pool, ws, Some("ann bob")).await.unwrap(), []);
    for i in 0..205 {
        touch(&pool, Some(other), "x", "bulk", at(NOW), &json!({ "i": i }))
            .await
            .unwrap();
    }
    assert_eq!(load_audit(&pool, other, None).await.unwrap().len(), 200);
}

#[sqlx::test(migrations = "./migrations")]
async fn views_read_the_rows(pool: PgPool) {
    let ws = workspace(&pool, "a").await;
    let c = connection(&pool, ws, "github").await;
    let p = product(&pool, ws, "p").await;
    let empty = product(&pool, ws, "empty").await;
    repository(&pool, ws, p, "acme/app").await;
    ticket_source(&pool, ws, p, c, "acme/app").await;
    tickets(&pool, ws, p).await;
    sqlx::query("UPDATE products SET staging_url = 'https://s.x', path_sets = '{\"ui\":[\"web/**\"]}' WHERE id = $1")
        .bind(p)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE ticket_sources SET last_polled_at = $1, last_error = 'boom'")
        .bind(at(NOW))
        .execute(&pool)
        .await
        .unwrap();

    let view = serde_json::to_value(load_products(&pool, ws).await.unwrap()).unwrap();
    assert_eq!(view["connections"][0]["name"], "github");
    assert_eq!(view["products"][0]["tickets"], 1);
    assert_eq!(view["products"][0]["pathSetsText"], "ui: web/**");
    assert_eq!(view["products"][0]["setup"]["open"], 0);
    assert_eq!(view["products"][0]["sources"][0]["connection"], "github");
    assert_eq!(view["products"][1]["setup"]["open"], 2);
    assert_eq!(view["products"][1]["id"], empty);

    let rows = load_connections(&pool, ws).await.unwrap();
    assert_eq!(rows.len(), 1);

    let health = load_health(&pool, ws, at(NOW)).await.unwrap();
    assert_eq!(health.sources[0].error.as_deref(), Some("boom"));
    assert_eq!(health.forges.len(), 1);

    let other = workspace(&pool, "b").await;
    product(&pool, other, "zzz").await;
    let assignable = load_assignable(&pool, &[(ws, "a".into()), (other, "b".into())])
        .await
        .unwrap();
    assert_eq!(assignable.len(), 2);
    assert_eq!(
        serde_json::to_value(&assignable).unwrap()[0]["products"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
