#![allow(dead_code)]

use bauherr_core::record::schema::{
    Criterion, CriterionStatus, RecordSource, RecordType, SourceForge, VerifyBy, VerifyKind,
};
use bauherr_server::store::StoreError;
use bauherr_server::store::records::{NewRecord, StoredRecord, create_record};
use sqlx::PgPool;

use crate::common::{REPO, World};

pub fn source(number: i64) -> RecordSource {
    RecordSource {
        forge: SourceForge::Github,
        repo: REPO.to_owned(),
        number,
        reporter: "jo".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    }
}

pub fn criterion(n: u32) -> Criterion {
    Criterion {
        id: format!("c{n}"),
        text: format!("criterion {n}"),
        verify: VerifyBy {
            kind: VerifyKind::Test,
            how: "a test".to_owned(),
        },
        status: CriterionStatus::Open,
        proof: Vec::new(),
    }
}

pub fn new_record(workspace: i64, product: i64, number: i64) -> NewRecord {
    NewRecord {
        workspace,
        product,
        source: source(number),
        kind: RecordType::Bug,
    }
}

/// A new record of `world` for issue `number`.
pub async fn fresh(pool: &PgPool, world: &World, number: i64) -> StoredRecord {
    let mut conn = pool.acquire().await.unwrap();
    create_record(
        &mut conn,
        &new_record(world.workspace, world.product, number),
    )
    .await
    .unwrap()
}

/// The sentence of a refusal, with the name of its kind in front: `VersionConflict: Record 1 ...`.
pub fn refusal<T: std::fmt::Debug>(result: Result<T, StoreError>) -> String {
    match result.unwrap_err() {
        StoreError::Record(error) => named(&error),
        StoreError::Run(error) => named(&error),
        StoreError::Memory(error) => named(&error),
        other => panic!("not a refusal: {other:?}"),
    }
}

fn named(error: &(impl std::fmt::Debug + std::fmt::Display)) -> String {
    let debug = format!("{error:?}");
    let kind = debug.split('(').next().unwrap();
    format!("{kind}: {error}")
}

async fn until(pool: &PgPool, what: &str, count: &'static str) {
    for _ in 0..500 {
        let seen: i64 = sqlx::query_scalar(count).fetch_one(pool).await.unwrap();
        if seen > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{what}");
}

/// Waits until a statement in this database is blocked by a lock: the other side of a race has arrived
/// and now depends on how the transaction that holds the lock ends.
pub async fn until_blocked(pool: &PgPool) {
    let waiting = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'";
    until(pool, "no statement waits for a lock", waiting).await;
}

/// Waits until a transaction in this database holds a record lock.
pub async fn until_locked(pool: &PgPool) {
    let held = "SELECT count(*) FROM pg_locks l JOIN pg_database d ON d.oid = l.database
                WHERE d.datname = current_database() AND l.locktype = 'advisory' AND l.granted";
    until(pool, "nobody holds a record lock", held).await;
}
