#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;

use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgExecutor, PgPool};

const SEED_SHORTCUTS_IN_THE_STORED_SHAPE: &str = r#"
    UPDATE records SET data = '{"v": 1, "goal": "", "criteria": [], "outOfScope": [], "risk": null,
      "decisions": [], "plan": {"steps": []}, "findings": [], "handoff": "", "result": null}'::jsonb || data
    WHERE NOT data ? 'v';
    UPDATE events SET data = '{"runId": "0", "patchId": "p0"}' WHERE type = 'verify.changes' AND data = '{}';
"#;

const TEMPLATE_IN_USE: &str = "55006";
const DUPLICATE_DATABASE: &str = "42P04";
const OLD_DUMP: &[u8] = include_bytes!("../fixtures/old.sql.gz");

fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn has_old(pool: &PgPool) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'old')")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The seeded database of the TypeScript server, loaded from the dump once per server. Tests that start together
/// each load a database of their own; the first rename wins and the others drop theirs.
async fn ensure_old(pool: &PgPool) {
    if has_old(pool).await {
        return;
    }
    let loading = format!("old_loading_{}_{}", std::process::id(), stamp());
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {loading}")))
        .execute(pool)
        .await
        .unwrap();
    let mut dump = String::new();
    GzDecoder::new(OLD_DUMP).read_to_string(&mut dump).unwrap();
    let mut target = connect(pool, &loading).await;
    sqlx::raw_sql(AssertSqlSafe(dump))
        .execute(&mut target)
        .await
        .unwrap();
    target.close().await.unwrap();
    let renamed = sqlx::query(AssertSqlSafe(format!(
        "ALTER DATABASE {loading} RENAME TO old"
    )))
    .execute(pool)
    .await;
    match renamed {
        Ok(_) => {}
        Err(sqlx::Error::Database(taken))
            if taken.code().as_deref() == Some(DUPLICATE_DATABASE) =>
        {
            sqlx::query(AssertSqlSafe(format!("DROP DATABASE {loading}")))
                .execute(pool)
                .await
                .unwrap();
        }
        Err(other) => panic!("{other}"),
    }
}

async fn connect(pool: &PgPool, database: &str) -> PgConnection {
    pool.connect_options()
        .as_ref()
        .clone()
        .database(database)
        .connect()
        .await
        .unwrap()
}

pub async fn source(pool: &PgPool, database: &str) -> PgConnection {
    if database == "old" {
        ensure_old(pool).await;
    }
    connect(pool, database).await
}

/// A database made from the seeded `old` with the seed shortcuts repaired and `changes` applied. Its name is its
/// own, so that two checkouts can run the suite on one server, and it is dropped with the value.
pub struct OldCopy<'a> {
    pool: &'a PgPool,
    name: String,
}

impl<'a> OldCopy<'a> {
    pub async fn make(pool: &'a PgPool, label: &str, changes: &'static str) -> Self {
        ensure_old(pool).await;
        let copy = Self {
            pool,
            name: format!("import_old_{label}_{}_{}", std::process::id(), stamp()),
        };
        let create = format!("CREATE DATABASE {} TEMPLATE old", copy.name);
        for attempt in 0.. {
            match sqlx::query(AssertSqlSafe(create.clone()))
                .execute(pool)
                .await
            {
                Ok(_) => break,
                Err(sqlx::Error::Database(busy))
                    if busy.code().as_deref() == Some(TEMPLATE_IN_USE) && attempt < 600 =>
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(other) => panic!("{other}"),
            }
        }
        let mut old = copy.connect().await;
        sqlx::raw_sql(SEED_SHORTCUTS_IN_THE_STORED_SHAPE)
            .execute(&mut old)
            .await
            .unwrap();
        sqlx::raw_sql(changes).execute(&mut old).await.unwrap();
        old.close().await.unwrap();
        copy
    }

    pub async fn connect(&self) -> PgConnection {
        source(self.pool, &self.name).await
    }

    pub async fn change(&self, changes: &'static str) {
        let mut old = self.connect().await;
        sqlx::raw_sql(changes).execute(&mut old).await.unwrap();
        old.close().await.unwrap();
    }
}

impl Drop for OldCopy<'_> {
    fn drop(&mut self) {
        let server = self.pool.connect_options().as_ref().clone();
        let drop = format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name);
        let dropped = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let mut server = server.connect().await?;
                    sqlx::query(AssertSqlSafe(drop)).execute(&mut server).await
                })
        })
        .join();
        if !std::thread::panicking() {
            dropped.unwrap().unwrap();
        }
    }
}

pub async fn rows<'e>(db: impl PgExecutor<'e>, table: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(db)
        .await
        .unwrap()
}

pub async fn text<'e>(db: impl PgExecutor<'e>, statement: &str) -> Option<String> {
    sqlx::query_scalar(AssertSqlSafe(statement.to_owned()))
        .fetch_one(db)
        .await
        .unwrap()
}
