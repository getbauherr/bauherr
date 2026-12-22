use std::collections::HashMap;

use bauherr_core::relations::Edge;
use sqlx::{FromRow, PgExecutor};

/// What a refusal sentence and the Workspace check need to know of a mirrored item.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct ItemFacts {
    pub id: i64,
    pub number: i64,
    pub repo: String,
    #[sqlx(rename = "workspace_id")]
    pub workspace: i64,
}

#[derive(FromRow)]
pub(super) struct EdgeRow {
    from_item_id: i64,
    to_item_id: i64,
    #[sqlx(rename = "type")]
    kind: String,
}

impl From<EdgeRow> for Edge {
    fn from(row: EdgeRow) -> Self {
        Self {
            from: row.from_item_id,
            to: row.to_item_id,
            kind: row.kind,
        }
    }
}

fn edges(rows: Vec<EdgeRow>) -> Vec<Edge> {
    rows.into_iter().map(Edge::from).collect()
}

/// Every edge of one type in the Workspace.
pub async fn load_edges(
    db: impl PgExecutor<'_>,
    workspace: i64,
    kind: &str,
) -> sqlx::Result<Vec<Edge>> {
    let rows = sqlx::query_as(
        "SELECT from_item_id, to_item_id, type FROM ticket_relations WHERE workspace_id = $1 AND type = $2",
    )
    .bind(workspace)
    .bind(kind)
    .fetch_all(db)
    .await?;
    Ok(edges(rows))
}

/// Every edge that starts or ends at the item, oldest first.
pub async fn edges_of_item(db: impl PgExecutor<'_>, item: i64) -> sqlx::Result<Vec<Edge>> {
    let rows = sqlx::query_as(
        "SELECT from_item_id, to_item_id, type FROM ticket_relations
         WHERE from_item_id = $1 OR to_item_id = $1 ORDER BY id",
    )
    .bind(item)
    .fetch_all(db)
    .await?;
    Ok(edges(rows))
}

/// Stores the edge; an edge that is already there stays as it is.
pub async fn insert_edge(db: impl PgExecutor<'_>, workspace: i64, edge: &Edge) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ticket_relations (workspace_id, from_item_id, to_item_id, type) VALUES ($1, $2, $3, $4)
         ON CONFLICT (from_item_id, to_item_id, type) DO NOTHING",
    )
    .bind(workspace)
    .bind(edge.from)
    .bind(edge.to)
    .bind(&edge.kind)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete_edge(db: impl PgExecutor<'_>, edge: &Edge) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM ticket_relations WHERE from_item_id = $1 AND to_item_id = $2 AND type = $3",
    )
    .bind(edge.from)
    .bind(edge.to)
    .bind(&edge.kind)
    .execute(db)
    .await?;
    Ok(())
}

/// The mirrored items with these ids, by id; an id that is not mirrored is left out.
pub async fn item_facts(
    db: impl PgExecutor<'_>,
    ids: &[i64],
) -> sqlx::Result<HashMap<i64, ItemFacts>> {
    let rows: Vec<ItemFacts> = sqlx::query_as(
        "SELECT id, number::bigint AS number, repo, workspace_id FROM mirror_items WHERE id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|facts| (facts.id, facts)).collect())
}

/// The item id of each mirrored issue of the repository, by issue number.
pub async fn items_by_number(
    db: impl PgExecutor<'_>,
    workspace: i64,
    repo: &str,
    numbers: &[i64],
) -> sqlx::Result<HashMap<i64, i64>> {
    if numbers.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT number::bigint, id FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND kind = 'issue' AND number = ANY($3)",
    )
    .bind(workspace)
    .bind(repo)
    .bind(numbers)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}
