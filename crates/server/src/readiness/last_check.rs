use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgExecutor;
use sqlx::types::Json;
use ts_rs::TS;

const KEY: &str = "readiness-check:";

/// When the daily check last ran for a ticket source, and the error it ended with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LastCheck {
    pub at: String,
    pub error: Option<String>,
}

pub async fn save_last_check(
    db: impl PgExecutor<'_>,
    source: i64,
    check: &LastCheck,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO instance_state (key, value) VALUES ($1, $2) \
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
    )
    .bind(format!("{KEY}{source}"))
    .bind(Json(check))
    .execute(db)
    .await?;
    Ok(())
}

/// The stored check; `None` when none ran or the stored value has another shape.
pub async fn load_last_check(
    db: impl PgExecutor<'_>,
    source: i64,
) -> sqlx::Result<Option<LastCheck>> {
    let value: Option<Value> =
        sqlx::query_scalar("SELECT value FROM instance_state WHERE key = $1")
            .bind(format!("{KEY}{source}"))
            .fetch_optional(db)
            .await?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}
