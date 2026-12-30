//! The before and after pictures of a Ticket as the pair rules of `bauherr_core::lifecycle::pairs` read them.

use bauherr_core::lifecycle::pairs::{Shot, ShotKind};
use sqlx::PgExecutor;

#[derive(sqlx::FromRow)]
struct ShotRow {
    id: i64,
    kind: String,
    screen: String,
    width: i32,
    proof_sha: String,
}

/// Every uploaded before and after picture of the record, oldest first.
pub async fn load_shots(db: impl PgExecutor<'_>, record_id: i64) -> Result<Vec<Shot>, sqlx::Error> {
    let rows: Vec<ShotRow> = sqlx::query_as(
        "SELECT id, kind, screen, width, proof_sha FROM attachments
         WHERE record_id = $1 AND kind IN ('before', 'after') AND content IS NOT NULL ORDER BY id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            let kind = ShotKind::from_word(&row.kind).ok_or_else(|| {
                sqlx::Error::Decode(format!("attachment {} has kind {}", row.id, row.kind).into())
            })?;
            Ok(Shot {
                id: row.id,
                kind,
                screen: row.screen,
                width: i64::from(row.width),
                sha: row.proof_sha,
            })
        })
        .collect()
}
