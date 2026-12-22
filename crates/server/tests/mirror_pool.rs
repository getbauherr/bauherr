#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use std::sync::atomic::{AtomicBool, Ordering};

use bauherr_core::intake::ItemKind;
use bauherr_server::mirror::sources::live_source;
use bauherr_server::mirror::{SyncResult, refresh_item};
use mirror_support::Mirror;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

async fn one_connection(options: PgPoolOptions, connect: PgConnectOptions) -> PgPool {
    options
        .max_connections(1)
        .connect_with(connect)
        .await
        .unwrap()
}

/// Runs `work` next to a second user of the pool and tells whether that one got a connection while `midway`
/// held and the work was not over.
async fn shared_midway<T>(
    pool: &PgPool,
    midway: &'static str,
    work: impl Future<Output = T>,
) -> (T, bool) {
    let done = AtomicBool::new(false);
    let other = async {
        let mut seen = false;
        while !done.load(Ordering::SeqCst) {
            let holds: bool = sqlx::query_scalar(midway).fetch_one(pool).await.unwrap();
            seen |= holds && !done.load(Ordering::SeqCst);
        }
        seen
    };
    let work = async {
        let out = work.await;
        done.store(true, Ordering::SeqCst);
        out
    };
    tokio::join!(work, other)
}

#[sqlx::test]
async fn a_poll_holds_no_connection_from_its_first_write_to_its_last(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = one_connection(options, connect).await;
    let m = Mirror::new(pool.clone()).await;
    m.issue("a").await;
    m.pull("fix", "").await;
    let stored_and_unfinished = "SELECT EXISTS (SELECT 1 FROM mirror_items)
        AND NOT EXISTS (SELECT 1 FROM ticket_sources WHERE last_polled_at IS NOT NULL)";

    let (result, shared) = shared_midway(&pool, stored_and_unfinished, m.sync()).await;

    let synced = SyncResult {
        synced: 1,
        failed: 0,
        paused: 0,
    };
    assert_eq!(result, synced);
    assert!(shared);
}

#[sqlx::test]
async fn the_refresh_of_one_item_holds_no_connection_while_it_reads_the_forge(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = one_connection(options, connect).await;
    let m = Mirror::new(pool.clone()).await;
    let issue = m.issue("a").await.number;
    let pull = m.pull("fix", "").await.0.number;
    let source = live_source(&pool, m.world.source).await.unwrap().unwrap();
    let cases = [
        (
            ItemKind::Issue,
            issue,
            "SELECT EXISTS (SELECT 1 FROM mirror_items WHERE kind = 'issue')",
        ),
        (
            ItemKind::Pr,
            pull,
            "SELECT EXISTS (SELECT 1 FROM mirror_items WHERE kind = 'pr')",
        ),
    ];

    let deps = m.deps();
    for (kind, number, stored) in cases {
        let work = refresh_item(&deps, &source, kind, number);
        let (items, shared) = shared_midway(&pool, stored, work).await;

        assert_eq!(items.unwrap().len(), 1, "{kind}");
        assert!(shared, "{kind}");
    }
}
