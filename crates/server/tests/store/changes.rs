use bauherr_core::events::Stage;
use bauherr_server::store::changes::{ChangeTable, ChangesView, changes, requested};
use bauherr_server::store::records::{WaitingOn, set_projection};
use serde_json::json;
use sqlx::PgPool;

use crate::common::{self, World};
use crate::support::{fresh, new_record};

async fn stamp(pool: &PgPool, workspace: i64) -> i64 {
    changes(pool, workspace, ChangeTable::ALL).await.unwrap().v
}

#[test]
fn the_tables_query_names_known_tables_only() {
    use ChangeTable::{AgentSessions, Events, Records};
    assert_eq!(requested(None).unwrap(), ChangeTable::ALL);
    assert_eq!(
        requested(Some("records,events")).unwrap(),
        [Records, Events]
    );
    assert_eq!(requested(Some("agent_sessions")).unwrap(), [AgentSessions]);
    for unknown in ["records;DROP", "records,", "", "accounts"] {
        assert_eq!(requested(Some(unknown)), None, "{unknown}");
    }
}

#[sqlx::test]
async fn the_stamp_is_the_newest_change_of_the_workspace_only(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    let untouched = [
        ChangeTable::Records,
        ChangeTable::Events,
        ChangeTable::StageRuns,
    ];
    assert_eq!(
        changes(&pool, world.workspace, &untouched).await.unwrap().v,
        0
    );

    let mine = fresh(&pool, &world, 1001).await.id;
    let first = stamp(&pool, world.workspace).await;
    assert!(first > 0);

    let mut conn = pool.acquire().await.unwrap();
    let other = new_record(elsewhere, world.product, 5);
    bauherr_server::store::records::create_record(&mut conn, &other)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE records SET updated_at = now() + interval '2 hours' WHERE workspace_id = $1",
    )
    .bind(elsewhere)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(stamp(&pool, world.workspace).await, first);

    sqlx::query("UPDATE records SET updated_at = now() + interval '1 hour' WHERE id = $1")
        .bind(mine)
        .execute(&pool)
        .await
        .unwrap();
    assert!(stamp(&pool, world.workspace).await >= first + 3_500_000);
}

#[sqlx::test]
async fn a_write_that_leaves_the_version_alone_still_moves_the_stamp(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let record = fresh(&pool, &world, 1001).await.id;
    sqlx::query("UPDATE records SET updated_at = '2026-11-19T10:00:00Z' WHERE id = $1")
        .bind(record)
        .execute(&pool)
        .await
        .unwrap();
    let before = changes(&pool, world.workspace, &[ChangeTable::Records])
        .await
        .unwrap();
    assert_eq!(before.v, 1_795_082_400_000);

    set_projection(&pool, record, Stage::Brief, WaitingOn::Owner)
        .await
        .unwrap();

    assert!(
        changes(&pool, world.workspace, &[ChangeTable::Records])
            .await
            .unwrap()
            .v
            > before.v
    );
}

#[sqlx::test]
async fn only_the_asked_tables_are_stamped(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    fresh(&pool, &world, 1001).await;
    sqlx::query(
        "UPDATE ticket_sources SET imported_at = '2026-11-19T10:00:00Z', facts_at = '2026-11-19T10:00:01.5Z'
         WHERE id = $1",
    )
    .bind(world.source)
    .execute(&pool)
    .await
    .unwrap();

    let asked = [ChangeTable::AgentSessions, ChangeTable::TicketSources];
    let view = changes(&pool, world.workspace, &asked).await.unwrap();

    assert_eq!(
        serde_json::to_value(&view).unwrap(),
        json!({ "v": 1_795_082_401_500_i64, "stamps": { "agent_sessions": null, "ticket_sources": 1_795_082_401_500_i64 } })
    );
    let sessions = changes(&pool, world.workspace, &[ChangeTable::AgentSessions])
        .await
        .unwrap();
    assert_eq!(sessions.v, 0);
    assert_eq!(
        changes(&pool, world.workspace, &[]).await.unwrap(),
        ChangesView::default()
    );
    let all = changes(&pool, world.workspace, ChangeTable::ALL)
        .await
        .unwrap();
    assert_eq!(all.stamps.len(), 8);
    assert!(
        all.stamps[&ChangeTable::Records].is_some()
            && all.stamps[&ChangeTable::Connections].is_some()
    );
}
