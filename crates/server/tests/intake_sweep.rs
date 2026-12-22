#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod intake_support;
mod writer_support;

use bauherr_server::intake::{
    ClassifyFilter, classified_in, load_intake_facts, mark_connected, parked_near, sweep,
};
use bauherr_server::store::records::read_record;
use chrono::TimeDelta;
use engine_support::BUILDER;
use intake_support::{Item, Setup, now};
use sqlx::PgPool;

#[sqlx::test]
async fn the_sweep_enters_reminds_resumes_and_counts(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::issue(1)).await;
    let reactions = setup.reactions();
    let deps = setup.sweep_deps(&reactions);
    assert_eq!(sweep(&deps, now()).await.unwrap(), 1);
    assert_eq!(sweep(&deps, now()).await.unwrap(), 0);
    let id = setup.id_of(1).await;
    assert_eq!(setup.rig.run_statuses(id).await, ["queued"]);
}

#[sqlx::test]
async fn the_sweep_wakes_a_parked_ticket_when_a_slot_is_free(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 1 WHERE id = $1")
        .await;
    let mut ids = Vec::new();
    for number in 1..=2 {
        setup
            .put(Item::issue(number).aged(TimeDelta::days(60)))
            .await;
        setup.enter().await;
        let id = setup.id_of(number).await;
        setup
            .rig
            .accepted(id, BUILDER, &engine_support::intake())
            .await;
        sqlx::query(
            "UPDATE stage_runs SET status = 'claimed' WHERE record_id = $1 AND stage = 'brief'",
        )
        .bind(id)
        .execute(setup.pool())
        .await
        .unwrap();
        ids.push(id);
    }
    assert!(setup.rig.view(ids[1]).await.parked.is_some());
    let reactions = setup.reactions();
    let deps = setup.sweep_deps(&reactions);
    sweep(&deps, now()).await.unwrap();
    assert!(setup.rig.view(ids[1]).await.parked.is_some());
    setup
        .set_product("UPDATE products SET backlog_brief_limit = 2 WHERE id = $1")
        .await;
    sweep(&deps, now()).await.unwrap();
    assert_eq!(setup.rig.view(ids[1]).await.parked, None);
}

#[sqlx::test]
async fn connecting_is_marked_once(pool: PgPool) {
    let setup = Setup::new(pool).await;
    sqlx::query("UPDATE products SET connected_at = NULL")
        .execute(setup.pool())
        .await
        .unwrap();
    mark_connected(setup.pool(), setup.product(), now())
        .await
        .unwrap();
    mark_connected(setup.pool(), setup.product(), now() + TimeDelta::days(1))
        .await
        .unwrap();
    let at: chrono::DateTime<chrono::Utc> = sqlx::query_scalar("SELECT connected_at FROM products")
        .fetch_one(setup.pool())
        .await
        .unwrap();
    assert_eq!(at, now());
}

#[sqlx::test]
async fn the_facts_list_what_is_missing_the_rounds_and_similar_issues(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let issue = setup
        .put(Item::issue(1).titled(
            "Export crashes on large files",
            "### What happened\n\nIt crashed\n\n### Where\n\n_No response_",
        ))
        .await;
    setup
        .put(Item::issue(2).titled("Export crashes with large files too", ""))
        .await;
    setup
        .put(Item::issue(3).titled("Unrelated colours", ""))
        .await;
    let id = setup.rig.bench.record(1).await.id;
    sqlx::query("INSERT INTO mirror_comments (workspace_id, item_id, forge_id, author, body, forge_created_at) VALUES ($1, $2, 'c1', 'bot', $3, $4), ($1, $2, 'c2', 'jo', 'On Linux', $5)")
        .bind(setup.rig.bench.world.workspace)
        .bind(issue)
        .bind(format!(
            "{}\n\nQuestions, round 1\n\n1. Which OS?\n   Suggested: Linux",
            bauherr_core::text::disclosure::DISCLOSURE
        ))
        .bind(now())
        .bind(now() + TimeDelta::hours(1))
        .execute(setup.pool())
        .await
        .unwrap();
    let stored = read_record(setup.pool(), id).await.unwrap();
    let mut conn = setup.pool().acquire().await.unwrap();
    let facts = load_intake_facts(&mut conn, &stored).await.unwrap();
    assert_eq!(
        facts.missing,
        ["what was expected", "steps to reproduce", "where"]
    );
    assert_eq!(
        facts
            .similar
            .iter()
            .map(|similar| similar.number)
            .collect::<Vec<_>>(),
        [2]
    );
    assert_eq!(facts.rounds.len(), 1);
    assert_eq!(facts.rounds[0].round, 1);
    assert_eq!(facts.rounds[0].replies, ["On Linux"]);
}

#[sqlx::test]
async fn classifying_one_workspace_ignores_the_others(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.put(Item::issue(1)).await;
    let mut conn = setup.pool().acquire().await.unwrap();
    let filter = ClassifyFilter {
        workspace: setup.rig.bench.world.workspace,
        product: None,
        now: now(),
    };
    assert_eq!(classified_in(&mut conn, &filter).await.unwrap().len(), 1);
    let other = ClassifyFilter {
        workspace: setup.rig.bench.world.workspace + 1,
        ..filter
    };
    assert!(classified_in(&mut conn, &other).await.unwrap().is_empty());
    assert!(parked_near(&mut conn, 0).await.unwrap().is_empty());
}

#[sqlx::test]
async fn after_a_sync_new_issues_enter(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let item = setup.put(Item::issue(1)).await;
    bauherr_server::intake::after_stored(
        setup.pool(),
        &setup.rig.engine,
        &setup.reactions(),
        now(),
        &[item],
    )
    .await
    .unwrap();
    assert_eq!(setup.ticketed().await, [1]);
}
