use bauherr_core::relations::{
    Edge, Presence, RELATION_TYPES, RelationRefused, check_relation, normalised, type_of,
};
use sqlx::{PgConnection, PgExecutor};

use super::RelationError;
use super::store::{delete_edge, insert_edge, item_facts, load_edges};

/// An edge the rules let in, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub edge: Edge,
    /// The edge is already stored: adding it again changes nothing.
    pub present: bool,
}

/// Checks a new edge against the edges of its type in the Workspace: both tickets in the Workspace, not to
/// itself, one parent, no loop.
pub async fn check_new_relation(
    conn: &mut PgConnection,
    workspace: i64,
    input: Edge,
) -> Result<Checked, RelationError> {
    let relation = type_of(&input.kind, &RELATION_TYPES)?;
    let edge = normalised(input, relation);
    let existing = load_edges(&mut *conn, workspace, relation.key).await?;
    let mut ids: Vec<i64> = existing
        .iter()
        .flat_map(|known| [known.from, known.to])
        .chain([edge.from, edge.to])
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let facts = item_facts(conn, &ids).await?;
    for id in [edge.from, edge.to] {
        if facts.get(&id).map(|item| item.workspace) != Some(workspace) {
            return Err(RelationRefused(format!("Ticket {id} is not in this Workspace.")).into());
        }
    }
    let label = |id: i64| format!("#{}", facts.get(&id).map_or(id, |item| item.number));
    let presence = check_relation(&edge, relation, &existing, &label)?;
    Ok(Checked {
        edge,
        present: presence == Presence::Present,
    })
}

/// Checks the edge and stores it, in the factory only: the forge is not told.
pub async fn add_relation(
    conn: &mut PgConnection,
    workspace: i64,
    input: Edge,
) -> Result<Edge, RelationError> {
    let Checked { edge, .. } = check_new_relation(&mut *conn, workspace, input).await?;
    insert_edge(conn, workspace, &edge).await?;
    Ok(edge)
}

/// Removes the edge from the store, in the factory only.
pub async fn remove_relation(db: impl PgExecutor<'_>, input: Edge) -> Result<Edge, RelationError> {
    let relation = type_of(&input.kind, &RELATION_TYPES)?;
    let edge = normalised(input, relation);
    delete_edge(db, &edge).await?;
    Ok(edge)
}
