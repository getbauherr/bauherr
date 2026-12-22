use bauherr_core::requests::{
    DraftData, DraftFile, DraftState, DraftView, draft_view as view_of, empty_draft,
};
use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor, PgPool};

use super::Result;
use crate::conversations::store::create_conversation;
use crate::db;

/// A stored request draft.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Draft {
    pub conversation_id: i64,
    pub workspace_id: i64,
    pub product_id: i64,
    #[sqlx(try_from = "String")]
    pub state: DraftStateWord,
    #[sqlx(json)]
    pub data: DraftData,
    pub issue_number: Option<i32>,
    pub record_id: Option<i64>,
    pub created_by: String,
}

/// A draft state read from its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftStateWord(pub DraftState);

impl TryFrom<String> for DraftStateWord {
    type Error = String;

    fn try_from(word: String) -> std::result::Result<Self, String> {
        DraftState::from_word(&word)
            .map(Self)
            .ok_or_else(|| format!("unknown draft state {word}"))
    }
}

/// What a save changes; a field left `None` keeps its value.
#[derive(Debug, Clone, Copy, Default)]
pub struct DraftChange<'a> {
    pub state: Option<DraftState>,
    pub data: Option<&'a DraftData>,
    pub issue_number: Option<i64>,
    pub record_id: Option<i64>,
}

macro_rules! select_draft {
    () => {
        "SELECT conversation_id, workspace_id, product_id, state, data, issue_number, record_id, created_by \
         FROM request_drafts WHERE conversation_id = $1"
    };
}

pub async fn create_draft(
    db: impl PgExecutor<'_>,
    conversation_id: i64,
    workspace: i64,
    product: i64,
    created_by: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO request_drafts (workspace_id, conversation_id, product_id, state, data, created_by)
         VALUES ($1, $2, $3, 'open', $4, $5)
         ON CONFLICT (conversation_id) DO NOTHING",
    )
    .bind(workspace)
    .bind(conversation_id)
    .bind(product)
    .bind(Json(empty_draft()))
    .bind(created_by)
    .execute(db)
    .await?;
    Ok(())
}

/// A new request: its conversation and an empty draft. `None` when the Product is not in the Workspace.
pub async fn start_request(
    pool: &PgPool,
    workspace: i64,
    product: i64,
    created_by: &str,
) -> Result<Option<i64>> {
    let known: Option<i64> =
        sqlx::query_scalar("SELECT id FROM products WHERE id = $1 AND workspace_id = $2")
            .bind(product)
            .bind(workspace)
            .fetch_optional(pool)
            .await?;
    if known.is_none() {
        return Ok(None);
    }
    let id = db::transaction(pool, async |conn: &mut PgConnection| {
        let id = create_conversation(&mut *conn, workspace, "New request", None).await?;
        create_draft(&mut *conn, id, workspace, product, created_by).await?;
        Ok::<_, sqlx::Error>(id)
    })
    .await?;
    Ok(Some(id))
}

pub async fn load_draft(
    db: &mut PgConnection,
    conversation_id: i64,
) -> sqlx::Result<Option<Draft>> {
    sqlx::query_as(select_draft!())
        .bind(conversation_id)
        .fetch_optional(db)
        .await
}

/// The draft, locking its row until the transaction ends.
pub async fn load_draft_for_update(
    db: &mut PgConnection,
    conversation_id: i64,
) -> sqlx::Result<Option<Draft>> {
    sqlx::query_as(concat!(select_draft!(), " FOR UPDATE"))
        .bind(conversation_id)
        .fetch_optional(db)
        .await
}

pub async fn save_draft(
    db: impl PgExecutor<'_>,
    conversation_id: i64,
    change: DraftChange<'_>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE request_drafts SET
           state = coalesce($2, state),
           data = coalesce($3, data),
           issue_number = coalesce($4, issue_number),
           record_id = coalesce($5, record_id),
           updated_at = now()
         WHERE conversation_id = $1",
    )
    .bind(conversation_id)
    .bind(change.state.map(DraftState::as_str))
    .bind(change.data.map(Json))
    .bind(
        change
            .issue_number
            .and_then(|number| i32::try_from(number).ok()),
    )
    .bind(change.record_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Every file of the conversation, sent or not.
pub async fn files_of(db: &mut PgConnection, conversation_id: i64) -> sqlx::Result<Vec<DraftFile>> {
    let rows: Vec<(i64, String, String, i32)> = sqlx::query_as(
        "SELECT id, name, content_type, byte_size FROM conversation_files
         WHERE conversation_id = $1 ORDER BY id",
    )
    .bind(conversation_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, content_type, bytes)| DraftFile {
            id,
            name,
            content_type,
            bytes: i64::from(bytes),
        })
        .collect())
}

/// The draft as the page shows it; `None` when the conversation has no draft.
pub async fn draft_view(
    db: &mut PgConnection,
    conversation_id: i64,
) -> sqlx::Result<Option<DraftView>> {
    let Some(draft) = load_draft(&mut *db, conversation_id).await? else {
        return Ok(None);
    };
    let files = files_of(db, conversation_id).await?;
    Ok(Some(view_of(
        draft.state.0,
        &draft.data,
        files,
        draft.issue_number.map(i64::from),
    )))
}
