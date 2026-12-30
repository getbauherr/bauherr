use std::collections::HashSet;

use super::types::{RELATION_TYPES, RelationRefused, RelationType, type_of};
use crate::record::schema::{ProposedRelation, RelationKind};
use crate::stages::Problem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: i64,
    pub to: i64,
    pub kind: String,
}

/// Names a ticket in a refusal sentence.
pub type Labeller<'a> = &'a dyn Fn(i64) -> String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    New,
    Present,
}

/// An undirected edge is stored with the smaller id first.
pub fn normalised(edge: Edge, relation: &RelationType) -> Edge {
    if !relation.directed && edge.from > edge.to {
        Edge {
            from: edge.to,
            to: edge.from,
            kind: edge.kind,
        }
    } else {
        edge
    }
}

fn path_between(edges: &[&Edge], start: i64, goal: i64) -> Option<Vec<i64>> {
    let mut seen = HashSet::from([start]);
    let mut queue = vec![vec![start]];
    let mut at = 0;
    while at < queue.len() {
        let path = queue[at].clone();
        at += 1;
        let last = *path.last()?;
        if last == goal {
            return Some(path);
        }
        for edge in edges {
            if edge.from == last && seen.insert(edge.to) {
                let mut longer = path.clone();
                longer.push(edge.to);
                queue.push(longer);
            }
        }
    }
    None
}

/// Whether `edge` is new, already there, or refused: not to itself, one parent only, no loop.
pub fn check_relation(
    edge: &Edge,
    relation: &RelationType,
    existing: &[Edge],
    label: Labeller,
) -> Result<Presence, RelationRefused> {
    if edge.from == edge.to {
        return Err(RelationRefused(format!(
            "{} cannot {} itself.",
            label(edge.from),
            relation.forward
        )));
    }
    let same: Vec<&Edge> = existing
        .iter()
        .filter(|entry| entry.kind == relation.key)
        .collect();
    if same
        .iter()
        .any(|entry| entry.from == edge.from && entry.to == edge.to)
    {
        return Ok(Presence::Present);
    }
    if relation.single_parent
        && let Some(parent) = same.iter().find(|entry| entry.from == edge.from)
    {
        return Err(RelationRefused(format!(
            "{} already {} {}: remove that first, a ticket has one parent.",
            label(edge.from),
            relation.forward,
            label(parent.to)
        )));
    }
    if !relation.loops_allowed
        && let Some(path) = path_between(&same, edge.to, edge.from)
    {
        let named: Vec<String> = std::iter::once(edge.from).chain(path).map(label).collect();
        return Err(RelationRefused(format!(
            "That would close a loop of \"{}\": {}.",
            relation.forward,
            named.join(&format!(" {} ", relation.forward))
        )));
    }
    Ok(Presence::New)
}

/// The edge a proposed relation of ticket `own` to `other` stands for.
pub fn edge_of(kind: RelationKind, own: i64, other: i64) -> Edge {
    match kind {
        RelationKind::BlockedBy => Edge {
            from: other,
            to: own,
            kind: "blocks".to_owned(),
        },
        RelationKind::PartOf => Edge {
            from: own,
            to: other,
            kind: "part-of".to_owned(),
        },
    }
}

/// The problems of a brief's proposed relations, checked in order against `edges` and each other.
///
/// `item_of` maps a ticket number to its mirrored item id; a number that is not mirrored is skipped.
pub fn refused_relations(
    own: i64,
    relations: &[ProposedRelation],
    item_of: &dyn Fn(i64) -> Option<i64>,
    edges: &mut Vec<Edge>,
    label: Labeller,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (at, relation) in relations.iter().enumerate() {
        let Some(other) = item_of(relation.ticket) else {
            continue;
        };
        let edge = edge_of(relation.kind, own, other);
        let checked = type_of(&edge.kind, &RELATION_TYPES)
            .and_then(|found| check_relation(&edge, found, edges, label));
        match checked {
            Ok(Presence::New) => edges.push(edge),
            Ok(Presence::Present) => {}
            Err(refused) => problems.push(Problem {
                path: format!("relations.{at}.ticket"),
                message: format!("#{}: {refused} Fix or drop this relation.", relation.ticket),
            }),
        }
    }
    problems
}
