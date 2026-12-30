//! The tables of the Retro: `retros` and `retro_messages`.

use bauherr_core::retro::prompt::{Message, MessageRole};
use bauherr_core::retro::schema::{Opening, Outcome, Parts, RetroState};
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{Connection, FromRow, PgConnection, PgExecutor, Row};

use crate::store::word_of;

#[derive(Debug, Clone, PartialEq)]
pub struct Retro {
    pub id: i64,
    pub workspace: i64,
    pub product: i64,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub label: String,
    pub state: RetroState,
    pub agreed: Vec<String>,
    pub opening: Option<Opening>,
    pub outcome: Option<Outcome>,
    /// The person id of whoever started it.
    pub created_by: String,
    pub at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for Retro {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let agreed: Json<Vec<String>> = row.try_get("agreed")?;
        let opening: Option<Json<Opening>> = row.try_get("opening")?;
        let outcome: Option<Json<Outcome>> = row.try_get("outcome")?;
        Ok(Self {
            id: row.try_get("id")?,
            workspace: row.try_get("workspace_id")?,
            product: row.try_get("product_id")?,
            from: row.try_get("range_from")?,
            to: row.try_get("range_to")?,
            label: row.try_get("range_label")?,
            state: word_of(row, "state", RetroState::from_word)?,
            agreed: agreed.0,
            opening: opening.map(|json| json.0),
            outcome: outcome.map(|json| json.0),
            created_by: row.try_get("created_by")?,
            at: row.try_get("created_at")?,
        })
    }
}

/// What starting a Retro stores.
#[derive(Debug, Clone, PartialEq)]
pub struct NewRetro {
    pub workspace: i64,
    pub product: i64,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub label: String,
    pub created_by: String,
    pub opening: Opening,
}

macro_rules! columns {
    () => {
        "id, workspace_id, product_id, range_from, range_to, range_label, state, agreed, opening, outcome, \
         created_by, created_at"
    };
}

struct MessageRow(Message);

impl FromRow<'_, PgRow> for MessageRow {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let parts: Option<Json<Parts>> = row.try_get("parts")?;
        Ok(Self(Message {
            id: row.try_get("id")?,
            role: word_of(row, "role", MessageRole::from_word)?,
            body: row.try_get("body")?,
            parts: parts.map(|json| json.0),
        }))
    }
}

pub async fn create_retro(db: impl PgExecutor<'_>, retro: &NewRetro) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO retros (workspace_id, product_id, range_from, range_to, range_label, state, agreed, \
           opening, created_by)
         VALUES ($1, $2, $3, $4, $5, 'open', '[]'::jsonb, $6, $7) RETURNING id",
    )
    .bind(retro.workspace)
    .bind(retro.product)
    .bind(retro.from)
    .bind(retro.to)
    .bind(&retro.label)
    .bind(Json(&retro.opening))
    .bind(&retro.created_by)
    .fetch_one(db)
    .await
}

pub async fn load_retro(
    db: impl PgExecutor<'_>,
    workspace: i64,
    retro: i64,
) -> sqlx::Result<Option<Retro>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM retros WHERE id = $1 AND workspace_id = $2"
    ))
    .bind(retro)
    .bind(workspace)
    .fetch_optional(db)
    .await
}

/// The Retros of a Product, newest first.
pub async fn retros_of_product(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Vec<Retro>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM retros WHERE workspace_id = $1 AND product_id = $2 ORDER BY id DESC"
    ))
    .bind(workspace)
    .bind(product)
    .fetch_all(db)
    .await
}

/// A message the owner or the model adds; `parts` is what an assistant message stores next to its text.
pub async fn add_message(
    db: impl PgExecutor<'_>,
    retro: &Retro,
    role: MessageRole,
    body: &str,
    parts: Option<&Parts>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO retro_messages (workspace_id, retro_id, role, body, parts) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(retro.workspace)
    .bind(retro.id)
    .bind(role.as_str())
    .bind(body)
    .bind(parts.map(Json))
    .execute(db)
    .await?;
    Ok(())
}

/// The first assistant message, written once however many callers race: the Retro row is locked and the
/// insert waits for an empty conversation.
pub async fn add_first_message(
    db: &mut PgConnection,
    retro: &Retro,
    body: &str,
    parts: &Parts,
) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("SELECT 1 FROM retros WHERE id = $1 FOR UPDATE")
        .bind(retro.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO retro_messages (workspace_id, retro_id, role, body, parts)
         SELECT $1, $2, 'assistant', $3, $4
         WHERE NOT EXISTS (SELECT 1 FROM retro_messages WHERE retro_id = $2)",
    )
    .bind(retro.workspace)
    .bind(retro.id)
    .bind(body)
    .bind(Json(parts))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// The newest open Retro of the Product and label that has no message yet.
pub async fn unopened_retro(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
    label: &str,
) -> sqlx::Result<Option<Retro>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM retros
         WHERE workspace_id = $1 AND product_id = $2 AND range_label = $3 AND state = 'open'
           AND NOT EXISTS (SELECT 1 FROM retro_messages WHERE retro_id = retros.id)
         ORDER BY id DESC LIMIT 1"
    ))
    .bind(workspace)
    .bind(product)
    .bind(label)
    .fetch_optional(db)
    .await
}

pub async fn messages_of(db: impl PgExecutor<'_>, retro: i64) -> sqlx::Result<Vec<Message>> {
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, body, parts FROM retro_messages WHERE retro_id = $1 ORDER BY id",
    )
    .bind(retro)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

pub async fn save_agreed(
    db: impl PgExecutor<'_>,
    retro: i64,
    agreed: &[String],
) -> sqlx::Result<()> {
    sqlx::query("UPDATE retros SET agreed = $2, updated_at = now() WHERE id = $1")
        .bind(retro)
        .bind(Json(agreed))
        .execute(db)
        .await?;
    Ok(())
}

pub async fn save_outcome(
    db: impl PgExecutor<'_>,
    retro: i64,
    outcome: &Outcome,
    state: RetroState,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE retros SET outcome = $2, state = $3, updated_at = now() WHERE id = $1")
        .bind(retro)
        .bind(Json(outcome))
        .bind(state.as_str())
        .execute(db)
        .await?;
    Ok(())
}
