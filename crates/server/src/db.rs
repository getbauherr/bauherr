use std::time::Duration;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};

use crate::config::DatabaseConfig;

pub static MIGRATOR: Migrator = sqlx::migrate!();

const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const RECORD_LOCK_SPACE: i32 = 145;

pub async fn connect(config: &DatabaseConfig) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(config.database_pool_max)
        .acquire_timeout(Duration::from_millis(config.database_pool_timeout_ms))
        .idle_timeout(IDLE_TIMEOUT)
        .connect(config.database_url.expose())
        .await
}

pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}

/// Runs `work` in one transaction: committed when it returns `Ok`, rolled back on `Err` or when dropped.
pub async fn transaction<T, E, F>(pool: &PgPool, work: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    let mut tx = pool.begin().await?;
    let value = work(&mut tx).await?;
    tx.commit().await?;
    Ok(value)
}

/// A transaction that is the only one working on `record_id` until it ends. Others wait.
pub async fn with_record_lock<T, E, F>(pool: &PgPool, record_id: i64, work: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    transaction(pool, async |conn: &mut PgConnection| {
        sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2::text))")
            .bind(RECORD_LOCK_SPACE)
            .bind(record_id)
            .execute(&mut *conn)
            .await?;
        work(conn).await
    })
    .await
}
