use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgExecutor};

use crate::store::StoreError;

const HTML: &str = "text/html";

/// The newest page of the mockup the last submitted Brief run attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlMockup {
    pub id: i64,
    pub run_id: i64,
    pub workspace_id: i64,
    pub caption: String,
    pub html: String,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    run_id: i64,
    workspace_id: i64,
    caption: String,
    content: Vec<u8>,
}

pub async fn latest_html_mockup(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Option<HtmlMockup>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT a.id, a.run_id, a.workspace_id, a.caption, a.content FROM attachments a
         WHERE a.record_id = $1 AND a.kind = 'mockup' AND a.content_type = $2
           AND a.content IS NOT NULL AND a.run_id = (
             SELECT s.id FROM stage_runs s
             WHERE s.record_id = $1 AND s.stage = 'brief' AND s.status = 'submitted'
             ORDER BY s.id DESC LIMIT 1)
         ORDER BY a.id DESC LIMIT 1",
    )
    .bind(record_id)
    .bind(HTML)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| HtmlMockup {
        id: row.id,
        run_id: row.run_id,
        workspace_id: row.workspace_id,
        caption: row.caption,
        html: String::from_utf8_lossy(&row.content).into_owned(),
    }))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Stores `html` as the next version of the mockup: same run, stage and caption as `previous`. The upload
/// token columns are filler: nobody can upload to this row.
pub async fn add_mockup_version(
    db: impl PgExecutor<'_>,
    record_id: i64,
    previous: &HtmlMockup,
    html: &str,
) -> Result<i64, StoreError> {
    let bytes = html.as_bytes();
    let mut token = [0u8; 32];
    getrandom::fill(&mut token).map_err(|_| StoreError::NoRandom)?;
    let id = sqlx::query_scalar(
        "INSERT INTO attachments (workspace_id, record_id, run_id, stage, kind, caption, content_type,
           byte_size, sha256, content, token_hash, lease_hash, expires_at)
         VALUES ($1, $2, $3, 'brief', 'mockup', $4, $5, $6, $7, $8, $9, 'refine', now())
         RETURNING id",
    )
    .bind(previous.workspace_id)
    .bind(record_id)
    .bind(previous.run_id)
    .bind(&previous.caption)
    .bind(HTML)
    .bind(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
    .bind(hex(&Sha256::digest(bytes)))
    .bind(bytes)
    .bind(hex(&token))
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// Whether the model Connection of the Workspace lets the Brief chat write mockup pages: the Connection the
/// `standard` model names (`<slug>/<model>`), else the first one; on unless it says `0`.
pub async fn writes_mockups(db: &mut PgConnection, workspace: i64) -> sqlx::Result<bool> {
    let standard: Option<String> =
        sqlx::query_scalar("SELECT model_by_tier ->> 'standard' FROM workspaces WHERE id = $1")
            .bind(workspace)
            .fetch_optional(&mut *db)
            .await?
            .flatten();
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT slug, config ->> 'writesMockups' FROM connections
         WHERE workspace_id = $1 AND kind = 'llm-provider' ORDER BY id",
    )
    .bind(workspace)
    .fetch_all(db)
    .await?;
    let named = standard
        .as_deref()
        .and_then(|model| model.split_once('/'))
        .map(|(slug, _)| slug);
    let chosen = rows
        .iter()
        .find(|(slug, _)| Some(slug.as_str()) == named)
        .or_else(|| rows.first());
    Ok(chosen.is_none_or(|(_, setting)| setting.as_deref() != Some("0")))
}
