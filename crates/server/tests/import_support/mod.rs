#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgExecutor, PgPool};

const SEED_SHORTCUTS_IN_THE_STORED_SHAPE: &str = r#"
    UPDATE records SET data = '{"v": 1, "goal": "", "criteria": [], "outOfScope": [], "risk": null,
      "decisions": [], "plan": {"steps": []}, "findings": [], "handoff": "", "result": null}'::jsonb || data
    WHERE NOT data ? 'v';
    UPDATE events SET data = '{"runId": "0", "patchId": "p0"}' WHERE type = 'verify.changes' AND data = '{}';
"#;

const TEMPLATE_IN_USE: &str = "55006";

pub async fn source(pool: &PgPool, database: &str) -> PgConnection {
    pool.connect_options()
        .as_ref()
        .clone()
        .database(database)
        .connect()
        .await
        .unwrap()
}

/// A database made from the seeded `old` with the seed shortcuts repaired and `changes` applied. Its name is its
/// own, so that two checkouts can run the suite on one server, and it is dropped with the value.
pub struct OldCopy<'a> {
    pool: &'a PgPool,
    name: String,
}

impl<'a> OldCopy<'a> {
    pub async fn make(pool: &'a PgPool, label: &str, changes: &'static str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let copy = Self {
            pool,
            name: format!("import_old_{label}_{}_{stamp}", std::process::id()),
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
