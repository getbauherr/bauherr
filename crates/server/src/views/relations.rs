//! The relation graph of a Workspace read per card: what a ticket blocks, what blocks it, its parts and parent.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::Serialize;
use sqlx::{FromRow, PgExecutor};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RelatedTicket {
    pub number: i64,
    pub title: String,
    pub stage: String,
    pub record_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Parts {
    pub done: usize,
    pub total: usize,
    pub tickets: Vec<RelatedTicket>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Parent {
    #[serde(flatten)]
    pub ticket: RelatedTicket,
    pub parts: Parts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CardRelations {
    pub blocks: Vec<RelatedTicket>,
    pub blocked_by: Vec<RelatedTicket>,
    pub parent: Option<Parent>,
    pub parts: Option<Parts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    Blocks,
    PartOf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub from: i64,
    pub to: i64,
    pub kind: EdgeKind,
}

/// A mirrored issue on the relation graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationItem {
    pub id: i64,
    pub number: i64,
    pub title: String,
    /// Open on the forge and still there.
    pub open: bool,
    pub gone: bool,
    /// The stored stage of its record, if it has one.
    pub stage: Option<String>,
    pub record_id: Option<i64>,
}

/// `Closed`, `Not on the board`, or the stage with a capital.
pub fn stage_word(open: bool, stage: Option<&str>) -> String {
    if !open {
        return "Closed".to_owned();
    }
    let Some(stage) = stage else {
        return "Not on the board".to_owned();
    };
    let mut chars = stage.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn ticket_of(item: &RelationItem) -> RelatedTicket {
    RelatedTicket {
        number: item.number,
        title: item.title.clone(),
        stage: stage_word(item.open, item.stage.as_deref()),
        record_id: item.record_id,
    }
}

type Links = HashMap<i64, Vec<i64>>;

fn downstream(start: i64, blocked: &Links, items: &HashMap<i64, RelationItem>) -> Vec<i64> {
    let mut seen = HashSet::from([start]);
    let mut queue = VecDeque::from([start]);
    let mut found = Vec::new();
    while let Some(id) = queue.pop_front() {
        for next in blocked.get(&id).into_iter().flatten() {
            if seen.contains(next) || !items.get(next).is_some_and(|item| item.open) {
                continue;
            }
            seen.insert(*next);
            found.push(*next);
            queue.push_back(*next);
        }
    }
    found
}

fn linked(edges: &[Edge], kind: EdgeKind, key_from: bool) -> Links {
    let mut grouped: Links = HashMap::new();
    for edge in edges.iter().filter(|edge| edge.kind == kind) {
        let (key, value) = if key_from {
            (edge.from, edge.to)
        } else {
            (edge.to, edge.from)
        };
        grouped.entry(key).or_default().push(value);
    }
    grouped
}

fn open_tickets(ids: &[i64], items: &HashMap<i64, RelationItem>) -> Vec<RelatedTicket> {
    let mut tickets: Vec<RelatedTicket> = ids
        .iter()
        .filter_map(|id| items.get(id))
        .filter(|item| item.open)
        .map(ticket_of)
        .collect();
    tickets.sort_by_key(|ticket| ticket.number);
    tickets
}

fn parts_of(ids: &[i64], items: &HashMap<i64, RelationItem>) -> Parts {
    let present: Vec<&RelationItem> = ids
        .iter()
        .filter_map(|id| items.get(id))
        .filter(|item| !item.gone)
        .collect();
    let mut tickets: Vec<RelatedTicket> = present.iter().map(|item| ticket_of(item)).collect();
    tickets.sort_by_key(|ticket| ticket.number);
    Parts {
        done: present
            .iter()
            .filter(|item| !item.open || item.stage.as_deref() == Some("done"))
            .count(),
        total: present.len(),
        tickets,
    }
}

/// The relations of every ticket that has any, by record id. A closed ticket blocks nothing and the chain
/// of blocked tickets does not pass through one.
pub fn relations_by_record(edges: &[Edge], items: &[RelationItem]) -> HashMap<i64, CardRelations> {
    let items: HashMap<i64, RelationItem> =
        items.iter().map(|item| (item.id, item.clone())).collect();
    let items = &items;
    let blocked = linked(edges, EdgeKind::Blocks, true);
    let blockers = linked(edges, EdgeKind::Blocks, false);
    let parents = linked(edges, EdgeKind::PartOf, true);
    let children = linked(edges, EdgeKind::PartOf, false);
    let mut result = HashMap::new();
    for item in items.values() {
        let Some(record_id) = item.record_id else {
            continue;
        };
        let parent = parents
            .get(&item.id)
            .and_then(|ids| ids.first())
            .and_then(|id| items.get(id))
            .map(|parent| Parent {
                ticket: ticket_of(parent),
                parts: parts_of(children.get(&parent.id).map_or(&[], Vec::as_slice), items),
            });
        let relations = CardRelations {
            blocks: if item.open {
                open_tickets(&downstream(item.id, &blocked, items), items)
            } else {
                Vec::new()
            },
            blocked_by: open_tickets(blockers.get(&item.id).map_or(&[], Vec::as_slice), items),
            parent,
            parts: children.get(&item.id).map(|own| parts_of(own, items)),
        };
        if !relations.blocks.is_empty()
            || !relations.blocked_by.is_empty()
            || relations.parts.is_some()
            || relations.parent.is_some()
        {
            result.insert(record_id, relations);
        }
    }
    result
}

#[derive(FromRow)]
struct EdgeRow {
    kind: String,
    from_id: i64,
    from_number: i32,
    from_title: String,
    from_state: String,
    from_gone: bool,
    from_record: Option<i64>,
    from_stage: Option<String>,
    to_id: i64,
    to_number: i32,
    to_title: String,
    to_state: String,
    to_gone: bool,
    to_record: Option<i64>,
    to_stage: Option<String>,
}

/// The `blocks` and `part-of` relations of the Workspace as relations per record.
pub async fn load_relations(
    db: impl PgExecutor<'_>,
    workspace: i64,
) -> sqlx::Result<HashMap<i64, CardRelations>> {
    let rows: Vec<EdgeRow> = sqlx::query_as(
        "SELECT e.type AS kind, \
           f.id AS from_id, f.number AS from_number, f.title AS from_title, f.state AS from_state, \
           f.gone_at IS NOT NULL AS from_gone, fr.id AS from_record, fr.stage AS from_stage, \
           t.id AS to_id, t.number AS to_number, t.title AS to_title, t.state AS to_state, \
           t.gone_at IS NOT NULL AS to_gone, tr.id AS to_record, tr.stage AS to_stage \
         FROM ticket_relations e \
         JOIN mirror_items f ON f.id = e.from_item_id \
         JOIN mirror_items t ON t.id = e.to_item_id \
         LEFT JOIN records fr ON fr.workspace_id = f.workspace_id AND fr.source_repo = f.repo \
           AND fr.source_number = f.number \
         LEFT JOIN records tr ON tr.workspace_id = t.workspace_id AND tr.source_repo = t.repo \
           AND tr.source_number = t.number \
         WHERE e.workspace_id = $1 AND e.type IN ('blocks', 'part-of') \
         ORDER BY e.id",
    )
    .bind(workspace)
    .fetch_all(db)
    .await?;
    let mut items = HashMap::new();
    let mut edges = Vec::with_capacity(rows.len());
    for row in rows {
        let kind = if row.kind == "blocks" {
            EdgeKind::Blocks
        } else {
            EdgeKind::PartOf
        };
        edges.push(Edge {
            from: row.from_id,
            to: row.to_id,
            kind,
        });
        for (id, number, title, state, gone, record_id, stage) in [
            (
                row.from_id,
                row.from_number,
                row.from_title,
                row.from_state,
                row.from_gone,
                row.from_record,
                row.from_stage,
            ),
            (
                row.to_id,
                row.to_number,
                row.to_title,
                row.to_state,
                row.to_gone,
                row.to_record,
                row.to_stage,
            ),
        ] {
            items.insert(
                id,
                RelationItem {
                    id,
                    number: i64::from(number),
                    title,
                    open: state == "open" && !gone,
                    gone,
                    stage,
                    record_id,
                },
            );
        }
    }
    let items: Vec<RelationItem> = items.into_values().collect();
    Ok(relations_by_record(&edges, &items))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, open: bool, stage: Option<&str>, gone: bool) -> (i64, RelationItem) {
        let record_id = stage.map(|_| id + 1000);
        (
            id,
            RelationItem {
                id,
                number: id + 100,
                title: format!("T{id}"),
                open,
                gone,
                stage: stage.map(str::to_owned),
                record_id,
            },
        )
    }

    fn live(id: i64) -> (i64, RelationItem) {
        item(id, true, Some("build"), false)
    }

    fn items(entries: impl IntoIterator<Item = (i64, RelationItem)>) -> Vec<RelationItem> {
        entries.into_iter().map(|(_, item)| item).collect()
    }

    fn blocks(from: i64, to: i64) -> Edge {
        Edge {
            from,
            to,
            kind: EdgeKind::Blocks,
        }
    }

    fn part_of(from: i64, to: i64) -> Edge {
        Edge {
            from,
            to,
            kind: EdgeKind::PartOf,
        }
    }

    fn numbers(tickets: &[RelatedTicket]) -> Vec<i64> {
        tickets.iter().map(|ticket| ticket.number).collect()
    }

    #[test]
    fn every_ticket_further_down_the_chain_counts_as_blocked_by_the_head() {
        let view = relations_by_record(
            &[blocks(1, 2), blocks(2, 3)],
            &items([live(1), live(2), live(3)]),
        );
        assert_eq!(numbers(&view[&1001].blocks), [102, 103]);
        assert_eq!(numbers(&view[&1002].blocks), [103]);
        assert_eq!(view[&1003].blocks.len(), 0);
        assert_eq!(numbers(&view[&1003].blocked_by), [102]);
    }

    #[test]
    fn a_closed_blocker_is_not_counted_and_the_chain_does_not_pass_it() {
        let closed = items([live(1), item(2, false, None, false), live(3)]);
        let view = relations_by_record(&[blocks(1, 2), blocks(2, 3)], &closed);
        assert!(!view.contains_key(&1001));
        assert!(!view.contains_key(&1003));
    }

    #[test]
    fn a_closed_ticket_blocks_nothing() {
        let view = relations_by_record(
            &[blocks(1, 2)],
            &items([item(1, false, None, false), live(2)]),
        );
        assert!(view.is_empty());
    }

    #[test]
    fn related_tickets_carry_the_stage_as_a_word() {
        let view = relations_by_record(
            &[blocks(1, 2), blocks(1, 3), blocks(1, 4)],
            &items([
                live(1),
                item(2, true, Some("verify"), false),
                (
                    3,
                    RelationItem {
                        record_id: None,
                        ..item(3, true, None, false).1
                    },
                ),
                item(4, false, Some("build"), false),
            ]),
        );
        let stages: Vec<_> = view[&1001]
            .blocks
            .iter()
            .map(|t| t.stage.as_str())
            .collect();
        assert_eq!(stages, ["Verify", "Not on the board"]);
    }

    #[test]
    fn parts_count_done_ones_and_each_part_knows_its_parent() {
        let view = relations_by_record(
            &[part_of(2, 1), part_of(3, 1), part_of(4, 1), part_of(5, 1)],
            &items([
                live(1),
                item(2, false, None, false),
                live(3),
                live(4),
                item(5, false, Some("build"), true),
            ]),
        );
        let parts = view[&1001].parts.as_ref().unwrap();
        assert_eq!((parts.done, parts.total), (1, 3));
        let parent = view[&1003].parent.as_ref().unwrap();
        assert_eq!(parent.ticket.number, 101);
        assert_eq!((parent.parts.done, parent.parts.total), (1, 3));
    }

    #[test]
    fn a_part_in_the_done_stage_counts_as_done() {
        let view = relations_by_record(
            &[part_of(2, 1)],
            &items([live(1), item(2, true, Some("done"), false)]),
        );
        assert_eq!(view[&1001].parts.as_ref().unwrap().done, 1);
    }

    #[test]
    fn tickets_without_relations_are_left_out() {
        assert!(relations_by_record(&[], &items([live(1)])).is_empty());
    }

    #[test]
    fn a_stage_word_is_closed_unplaced_or_capitalised() {
        assert_eq!(stage_word(false, Some("build")), "Closed");
        assert_eq!(stage_word(true, None), "Not on the board");
        assert_eq!(stage_word(true, Some("ship")), "Ship");
    }
}
