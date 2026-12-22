#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use bauherr_server::db;
use bauherr_server::error::ApiError;
use sqlx::{PgConnection, PgPool};

async fn workspaces(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn record_is_free(pool: &PgPool, record: i64) -> bool {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(145, hashtext($1::text))")
        .bind(record)
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn migrate_builds_the_schema_and_is_repeatable(pool: PgPool) {
    db::migrate(&pool).await.unwrap();
    db::migrate(&pool).await.unwrap();
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables
         WHERE table_schema = 'public' AND table_name <> '_sqlx_migrations'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 36);
}

#[sqlx::test]
async fn a_transaction_commits_on_ok_and_rolls_back_on_err(pool: PgPool) {
    let insert = async |conn: &mut PgConnection, slug: &str| {
        sqlx::query("INSERT INTO workspaces (name, slug) VALUES ($1, $1)")
            .bind(slug)
            .execute(conn)
            .await
    };

    let kept: Result<u64, ApiError> = db::transaction(&pool, async |conn| {
        Ok(insert(conn, "kept").await?.rows_affected())
    })
    .await;
    assert_eq!(kept.unwrap(), 1);

    let dropped: Result<(), ApiError> = db::transaction(&pool, async |conn| {
        insert(conn, "dropped").await?;
        Err(ApiError::Stale("someone was faster".to_owned()))
    })
    .await;
    assert!(matches!(dropped, Err(ApiError::Stale(_))));
    assert_eq!(workspaces(&pool).await, 1);
}

#[sqlx::test]
async fn a_record_lock_keeps_others_out_until_the_work_ends(pool: PgPool) {
    let inside = pool.clone();
    let seen: Result<(bool, bool), sqlx::Error> = tokio::spawn(async move {
        db::with_record_lock(&inside.clone(), 7, async |conn| {
            sqlx::query("INSERT INTO workspaces (name, slug) VALUES ('w', 'w')")
                .execute(conn)
                .await?;
            Ok((
                record_is_free(&inside, 7).await,
                record_is_free(&inside, 8).await,
            ))
        })
        .await
    })
    .await
    .unwrap();

    assert_eq!(seen.unwrap(), (false, true));
    assert!(record_is_free(&pool, 7).await);
    assert_eq!(workspaces(&pool).await, 1);
}
