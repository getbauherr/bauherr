use bauherr_core::relations::{Edge, ForgeField, RELATION_TYPES, RelationType, TicketIs};
use bauherr_forge::Issue;
use sqlx::PgConnection;

use super::store::{delete_edge, edges_of_item, insert_edge, items_by_number};

/// The issue numbers the forge links to `issue` in the field of this relation type.
pub fn forge_numbers(issue: &Issue, relation: &RelationType) -> Vec<i64> {
    let numbers = match relation.forge.map(|link| link.field) {
        Some(ForgeField::Parent) => issue.parent.into_iter().collect(),
        Some(ForgeField::BlockedBy) => issue.blocked_by.clone(),
        None => Vec::new(),
    };
    numbers.into_iter().filter(|number| *number > 0).collect()
}

/// Makes the stored edges of `item` say what the forge says about `issue`. Only the types the forge keeps
/// are touched, and of those only the edges the issue itself holds; a linked issue that is not mirrored is
/// passed over.
pub async fn sync_relations(
    conn: &mut PgConnection,
    workspace: i64,
    repo: &str,
    item: i64,
    issue: &Issue,
) -> sqlx::Result<()> {
    let stored = edges_of_item(&mut *conn, item).await?;
    for relation in &RELATION_TYPES {
        let Some(link) = relation.forge else {
            continue;
        };
        let others =
            items_by_number(&mut *conn, workspace, repo, &forge_numbers(issue, relation)).await?;
        let mut others: Vec<i64> = others.into_values().collect();
        others.sort_unstable();
        let wanted: Vec<Edge> = others
            .into_iter()
            .map(|other| {
                let (from, to) = ends(link.ticket_is, item, other);
                Edge {
                    from,
                    to,
                    kind: relation.key.to_owned(),
                }
            })
            .collect();
        let current: Vec<&Edge> = stored
            .iter()
            .filter(|edge| edge.kind == relation.key && holder(link.ticket_is, edge) == item)
            .collect();
        for edge in current.iter().filter(|edge| !wanted.contains(edge)) {
            delete_edge(&mut *conn, edge).await?;
        }
        for edge in wanted.iter().filter(|edge| !current.contains(edge)) {
            insert_edge(&mut *conn, workspace, edge).await?;
        }
    }
    Ok(())
}

fn ends(ticket_is: TicketIs, item: i64, other: i64) -> (i64, i64) {
    match ticket_is {
        TicketIs::To => (other, item),
        TicketIs::From => (item, other),
    }
}

fn holder(ticket_is: TicketIs, edge: &Edge) -> i64 {
    match ticket_is {
        TicketIs::To => edge.to,
        TicketIs::From => edge.from,
    }
}
