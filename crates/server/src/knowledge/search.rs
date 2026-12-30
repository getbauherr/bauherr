use serde::Serialize;
use sqlx::PgExecutor;

use super::Knowledge;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Citation {
    pub source: String,
    pub path: String,
    pub heading: String,
    pub commit: String,
    pub text: String,
}

const SEARCH: &str = "
    SELECT c.source, c.path, coalesce(c.heading, '') AS heading, c.commit, c.text
    FROM knowledge_chunks c
    WHERE c.workspace_id = $1 AND (c.layer <> 'product' OR c.product = $2)
      AND to_tsvector('simple', coalesce(c.heading, '') || ' ' || coalesce(c.text, ''))
        @@ websearch_to_tsquery('simple', $3)
      AND NOT EXISTS (
        SELECT 1 FROM knowledge_chunks o
        WHERE o.workspace_id = c.workspace_id AND o.logical = c.logical
          AND (o.layer <> 'product' OR o.product = $2)
          AND CASE o.layer WHEN 'product' THEN 2 ELSE 1 END > CASE c.layer WHEN 'product' THEN 2 ELSE 1 END)
    ORDER BY ts_rank(
        to_tsvector('simple', coalesce(c.heading, '') || ' ' || coalesce(c.text, '')),
        websearch_to_tsquery('simple', $3)) DESC, c.path, c.id
    LIMIT $4";

/// Chunks matching `query`, the Product layer winning over the Workspace layer for the same logical path.
/// A Product's chunks are visible only when `product` is its slug.
pub async fn find(
    db: impl PgExecutor<'_>,
    workspace_id: i64,
    query: &str,
    limit: i64,
    product: Option<&str>,
) -> Result<Vec<Citation>, sqlx::Error> {
    sqlx::query_as(SEARCH)
        .bind(workspace_id)
        .bind(product)
        .bind(query)
        .bind(limit)
        .fetch_all(db)
        .await
}

impl Knowledge<'_> {
    /// Searches the index of the Workspace, indexing it first when it never was.
    pub async fn search(
        &self,
        workspace_id: i64,
        query: &str,
        limit: i64,
        product: Option<&str>,
    ) -> Result<Vec<Citation>, sqlx::Error> {
        let (indexed,): (bool,) =
            sqlx::query_as("SELECT knowledge_indexed IS NOT NULL FROM workspaces WHERE id = $1")
                .bind(workspace_id)
                .fetch_one(self.pool)
                .await?;
        if !indexed {
            self.resync(workspace_id).await?;
        }
        find(self.pool, workspace_id, query, limit, product).await
    }
}
