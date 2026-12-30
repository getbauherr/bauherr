//! Pictures and mockups of a Ticket or a run, as lists for the pages and as bytes for the image route.

use bauherr_core::lifecycle::pairs::screen_of;
use serde::Serialize;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

use crate::attachments::image::{AttachmentType, attachment_type_of};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachmentView {
    pub id: i64,
    pub caption: String,
    pub screen: String,
    pub bytes: i64,
    pub html: bool,
}

#[derive(FromRow)]
struct ViewRow {
    id: i64,
    caption: String,
    byte_size: i64,
    content_type: String,
}

impl From<ViewRow> for AttachmentView {
    fn from(row: ViewRow) -> Self {
        Self {
            screen: screen_of(&row.caption).to_owned(),
            html: row.content_type == AttachmentType::Html.as_str(),
            id: row.id,
            caption: row.caption,
            bytes: row.byte_size,
        }
    }
}

/// The mockups of the latest submitted Brief run of the record, the newest of each caption, in id order.
pub async fn load_mockups(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Vec<AttachmentView>> {
    let rows: Vec<ViewRow> = sqlx::query_as(
        "SELECT * FROM ( \
           SELECT DISTINCT ON (a.caption) a.id, a.caption, coalesce(a.byte_size, 0)::bigint AS byte_size, \
             a.content_type \
           FROM attachments a \
           WHERE a.kind = 'mockup' AND a.content IS NOT NULL AND a.run_id = ( \
             SELECT s.id FROM stage_runs s \
             WHERE s.record_id = $1 AND s.stage = 'brief' AND s.status = 'submitted' \
             ORDER BY s.id DESC LIMIT 1) \
           ORDER BY a.caption, a.id DESC) latest \
         ORDER BY id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// The mockups of one run, in id order.
pub async fn load_run_mockups(
    db: impl PgExecutor<'_>,
    run_id: i64,
) -> sqlx::Result<Vec<AttachmentView>> {
    let rows: Vec<ViewRow> = sqlx::query_as(
        "SELECT id, caption, coalesce(byte_size, 0)::bigint AS byte_size, content_type FROM attachments \
         WHERE run_id = $1 AND kind = 'mockup' AND content IS NOT NULL ORDER BY id",
    )
    .bind(run_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Every uploaded attachment of one run, in id order.
pub async fn load_run_attachments(
    db: impl PgExecutor<'_>,
    run_id: i64,
) -> sqlx::Result<Vec<AttachmentView>> {
    let rows: Vec<ViewRow> = sqlx::query_as(
        "SELECT id, caption, coalesce(byte_size, 0)::bigint AS byte_size, content_type FROM attachments \
         WHERE run_id = $1 AND content IS NOT NULL ORDER BY id",
    )
    .bind(run_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// A stored picture or mockup with the Workspace, Product and record it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    pub workspace: i64,
    pub product: i64,
    pub record: i64,
    pub content_type: AttachmentType,
    pub bytes: Vec<u8>,
}

#[derive(FromRow)]
struct ImageRow {
    workspace_id: i64,
    record_id: i64,
    product_id: i64,
    content: Vec<u8>,
}

/// The attachment with its bytes; `None` when it has no content yet or the bytes are neither a picture nor
/// an HTML page. The type is read from the bytes, not from the row.
pub async fn read_image(db: impl PgExecutor<'_>, id: i64) -> sqlx::Result<Option<StoredImage>> {
    let row: Option<ImageRow> = sqlx::query_as(
        "SELECT a.workspace_id, a.record_id, r.product_id, a.content FROM attachments a \
         JOIN records r ON r.id = a.record_id \
         WHERE a.id = $1 AND a.content IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|row| {
        let content_type = attachment_type_of(&row.content)?;
        Some(StoredImage {
            workspace: row.workspace_id,
            product: row.product_id,
            record: row.record_id,
            content_type,
            bytes: row.content,
        })
    }))
}
