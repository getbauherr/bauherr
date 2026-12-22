//! Memory documents: one per scope, append-only. The version with the highest id is the document.

use bauherr_core::decisions::{Person, may_decide};
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgConnection, PgExecutor, Row};

use super::{Result, word_of, words};

pub const DOCUMENT_MAX_LINES: usize = 200;

words! {
    pub enum DocumentScope {
        Factory = "factory",
        Workspace = "workspace",
        Product = "product",
    }
}

words! {
    pub enum DocumentReason {
        Edited = "edited",
        Retro = "retro",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentTarget {
    Factory,
    Workspace { workspace: i64 },
    Product { workspace: i64, product: i64 },
}

impl DocumentTarget {
    pub const fn scope(self) -> DocumentScope {
        match self {
            Self::Factory => DocumentScope::Factory,
            Self::Workspace { .. } => DocumentScope::Workspace,
            Self::Product { .. } => DocumentScope::Product,
        }
    }

    const fn workspace(self) -> Option<i64> {
        match self {
            Self::Factory => None,
            Self::Workspace { workspace } | Self::Product { workspace, .. } => Some(workspace),
        }
    }

    const fn product(self) -> Option<i64> {
        match self {
            Self::Product { product, .. } => Some(product),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentVersion {
    pub id: i64,
    pub body: String,
    /// The person id of who saved it.
    pub author: String,
    pub reason: DocumentReason,
    pub at: DateTime<Utc>,
}

impl FromRow<'_, PgRow> for DocumentVersion {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            body: row.try_get("body")?,
            author: row.try_get("author")?,
            reason: word_of(row, "reason", DocumentReason::from_word)?,
            at: row.try_get("created_at")?,
        })
    }
}

/// The part of one document a run is told.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MemoryPart {
    pub scope: DocumentScope,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    #[error("{0}")]
    MemoryNotFound(String),
    #[error("{0}")]
    MemoryInvalid(String),
    #[error("{0}")]
    NotAllowedToChangeMemory(String),
}

fn lines_of(body: &str) -> usize {
    if body.is_empty() {
        return 0;
    }
    body.strip_suffix('\n').unwrap_or(body).split('\n').count()
}

async fn allowed(conn: &mut PgConnection, person: &Person, target: DocumentTarget) -> Result<()> {
    let Some(workspace) = target.workspace() else {
        if person.role != "admin" {
            return Err(MemoryError::NotAllowedToChangeMemory(format!(
                "Person {} may not change the factory document: ask an Admin.",
                person.id
            ))
            .into());
        }
        return Ok(());
    };
    if !may_decide(person, workspace) {
        return Err(MemoryError::NotAllowedToChangeMemory(format!(
            "Person {} may not change this document: ask a Bauherr of it.",
            person.id
        ))
        .into());
    }
    if let Some(product) = target.product() {
        let owner: Option<i64> =
            sqlx::query_scalar("SELECT workspace_id FROM products WHERE id = $1")
                .bind(product)
                .fetch_optional(conn)
                .await?;
        if owner != Some(workspace) {
            return Err(
                MemoryError::MemoryNotFound("This Product does not exist.".to_owned()).into(),
            );
        }
    }
    Ok(())
}

/// Every version of the document, newest first.
pub async fn document_versions(
    db: impl PgExecutor<'_>,
    target: DocumentTarget,
) -> Result<Vec<DocumentVersion>> {
    let versions = sqlx::query_as(
        "SELECT id, body, author, reason, created_at FROM memory_document_versions
         WHERE scope = $1 AND ($1 <> 'workspace' OR workspace_id = $2) AND ($1 <> 'product' OR product_id = $3)
         ORDER BY id DESC",
    )
    .bind(target.scope().as_str())
    .bind(target.workspace())
    .bind(target.product())
    .fetch_all(db)
    .await?;
    Ok(versions)
}

/// The document as it stands; empty when it was never saved.
pub async fn read_document(db: impl PgExecutor<'_>, target: DocumentTarget) -> Result<String> {
    let body: Option<String> = sqlx::query_scalar(
        "SELECT body FROM memory_document_versions
         WHERE scope = $1 AND ($1 <> 'workspace' OR workspace_id = $2) AND ($1 <> 'product' OR product_id = $3)
         ORDER BY id DESC LIMIT 1",
    )
    .bind(target.scope().as_str())
    .bind(target.workspace())
    .bind(target.product())
    .fetch_optional(db)
    .await?;
    Ok(body.unwrap_or_default())
}

/// Saves a new version. The factory document takes an Admin, the others someone who may decide in the
/// Workspace; a document has at most `DOCUMENT_MAX_LINES` lines.
pub async fn save_document(
    conn: &mut PgConnection,
    person: &Person,
    target: DocumentTarget,
    body: &str,
    reason: DocumentReason,
) -> Result<DocumentVersion> {
    allowed(&mut *conn, person, target).await?;
    let lines = lines_of(body);
    if lines > DOCUMENT_MAX_LINES {
        return Err(MemoryError::MemoryInvalid(format!(
            "The document has {lines} lines, {} too many: keep it to {DOCUMENT_MAX_LINES}.",
            lines - DOCUMENT_MAX_LINES
        ))
        .into());
    }
    let saved = sqlx::query_as(
        "INSERT INTO memory_document_versions (workspace_id, product_id, scope, body, author, reason)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, body, author, reason, created_at",
    )
    .bind(target.workspace())
    .bind(target.product())
    .bind(target.scope().as_str())
    .bind(body)
    .bind(&person.id)
    .bind(reason.as_str())
    .fetch_one(conn)
    .await?;
    Ok(saved)
}

/// What a run of the Product is told: `parts_for` picks the text of its stage from each document, and
/// the documents that have some come back in the order factory, Workspace, Product.
pub async fn select_document_parts(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
    parts_for: impl Fn(&str) -> String,
) -> Result<Vec<MemoryPart>> {
    let latest: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (scope) scope, body FROM memory_document_versions
         WHERE scope = 'factory' OR (scope = 'workspace' AND workspace_id = $1)
           OR (scope = 'product' AND product_id = $2)
         ORDER BY scope, id DESC",
    )
    .bind(workspace)
    .bind(product)
    .fetch_all(db)
    .await?;
    let parts = DocumentScope::ALL.iter().filter_map(|scope| {
        let (_, body) = latest.iter().find(|(word, _)| word == scope.as_str())?;
        let text = parts_for(body);
        (!text.is_empty()).then_some(MemoryPart {
            scope: *scope,
            text,
        })
    });
    Ok(parts.collect())
}
