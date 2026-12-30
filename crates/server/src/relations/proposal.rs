use std::collections::HashMap;

use bauherr_core::record::schema::ProposedRelation;
use bauherr_core::relations::Edge;
use bauherr_core::stages::Problem;
use sqlx::PgConnection;

use super::store::EdgeRow;

/// The problems of the relations a Brief proposes for the record's ticket, checked against every stored edge
/// of the Workspace and against each other. A proposed ticket that is not mirrored is passed over, and so is
/// everything when the record's own issue is not mirrored.
pub async fn refused_relations(
    conn: &mut PgConnection,
    record_id: i64,
    relations: &[ProposedRelation],
) -> sqlx::Result<Vec<Problem>> {
    if relations.is_empty() {
        return Ok(Vec::new());
    }
    let own_number: i64 = sqlx::query_scalar(
        "SELECT (r.data->'source'->>'number')::bigint FROM records r WHERE r.id = $1",
    )
    .bind(record_id)
    .fetch_one(&mut *conn)
    .await?;
    let numbers: Vec<i64> = std::iter::once(own_number)
        .chain(relations.iter().map(|relation| relation.ticket))
        .collect();
    let own: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT m.number::bigint, m.id FROM records r JOIN mirror_items m
           ON m.workspace_id = r.workspace_id AND m.repo = r.data->'source'->>'repo' AND m.kind = 'issue'
         WHERE r.id = $1 AND m.number = ANY($2)",
    )
    .bind(record_id)
    .bind(&numbers)
    .fetch_all(&mut *conn)
    .await?;
    let ids: HashMap<i64, i64> = own.into_iter().collect();
    let Some(own_id) = ids.get(&own_number).copied() else {
        return Ok(Vec::new());
    };
    let stored: Vec<EdgeRow> = sqlx::query_as(
        "SELECT e.from_item_id, e.to_item_id, e.type FROM ticket_relations e
         JOIN records r ON r.workspace_id = e.workspace_id WHERE r.id = $1",
    )
    .bind(record_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut edges: Vec<Edge> = stored.into_iter().map(Edge::from).collect();
    let named: Vec<i64> = edges
        .iter()
        .flat_map(|edge| [edge.from, edge.to])
        .chain(ids.values().copied())
        .collect();
    let labelled: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT m.id, m.number::bigint FROM mirror_items m JOIN records r ON r.workspace_id = m.workspace_id
         WHERE r.id = $1 AND m.id = ANY($2)",
    )
    .bind(record_id)
    .bind(&named)
    .fetch_all(conn)
    .await?;
    let number_of: HashMap<i64, i64> = labelled.into_iter().collect();
    let label = |id: i64| format!("#{}", number_of.get(&id).copied().unwrap_or(id));
    Ok(bauherr_core::relations::refused_relations(
        own_id,
        relations,
        &|number| ids.get(&number).copied(),
        &mut edges,
        &label,
    ))
}
