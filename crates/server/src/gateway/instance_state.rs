use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::PgPool;
use sqlx::types::Json;

/// The value stored under `key`; `None` when there is none or it no longer has the shape `T`.
pub async fn get_state<T: DeserializeOwned>(
    pool: &PgPool,
    key: &str,
) -> Result<Option<T>, sqlx::Error> {
    let row: Option<Json<serde_json::Value>> =
        sqlx::query_scalar("SELECT value FROM instance_state WHERE key = $1")
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|Json(value)| serde_json::from_value(value).ok()))
}

pub async fn set_state<T: Serialize>(
    pool: &PgPool,
    key: &str,
    value: &T,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO instance_state (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
    )
    .bind(key)
    .bind(Json(value))
    .execute(pool)
    .await?;
    Ok(())
}
