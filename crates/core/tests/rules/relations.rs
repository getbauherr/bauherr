use bauherr_core::events::{Closed, Stage};
use bauherr_core::lifecycle::{Blocker, BlockerState};
use bauherr_core::record::schema::{ProposedRelation, RelationKind};
use bauherr_core::relations::{
    Edge, ForgeField, Part, Presence, RELATION_TYPES, RelationType, TicketIs, blocker_of,
    blocking_keys, check_relation, edge_of, normalised, part_finished, parts_unfinished,
    refused_relations, state_of, type_of,
};
use bauherr_core::state::State;
use serde_json::{Value, json};

use crate::support::{answer, same, vectors};

fn edge(value: &Value) -> Edge {
    Edge {
        from: value["from"].as_i64().unwrap(),
        to: value["to"].as_i64().unwrap(),
        kind: value["type"].as_str().unwrap().to_owned(),
    }
}

fn edge_json(edge: &Edge) -> Value {
    json!({ "from": edge.from, "to": edge.to, "type": edge.kind })
}

fn label(number: i64) -> String {
    format!("#{number}")
}

#[test]
fn checks_a_relation_like_the_typescript() {
    for row in vectors("relations") {
        if row.get("edge").is_some() {
            let edge = edge(&row["edge"]);
            let existing: Vec<Edge> = row["existing"]
                .as_array()
                .unwrap()
                .iter()
                .map(self::edge)
                .collect();
            let found = type_of(&edge.kind, &RELATION_TYPES)
                .and_then(|relation| check_relation(&edge, relation, &existing, &label));
            let got = answer(found.map(|presence| match presence {
                Presence::New => "new",
                Presence::Present => "present",
            }));
            same(&got, &row["out"], &row);
        } else if let Some(key) = row.get("key") {
            let got =
                answer(type_of(key.as_str().unwrap(), &RELATION_TYPES).map(|found| found.key));
            same(&got, &row["out"], &row);
        } else {
            let original = self::edge(&row["normalise"]);
            let relation = type_of(&original.kind, &RELATION_TYPES).unwrap();
            same(
                &edge_json(&normalised(original, relation)),
                &row["out"],
                &row,
            );
        }
    }
}

#[test]
fn names_a_loop_and_a_second_parent_in_the_refusal() {
    let blocks = |from, to| Edge {
        from,
        to,
        kind: "blocks".to_owned(),
    };
    let relation = type_of("blocks", &RELATION_TYPES).unwrap();
    let refused = check_relation(
        &blocks(3, 1),
        relation,
        &[blocks(1, 2), blocks(2, 3)],
        &label,
    )
    .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "That would close a loop of \"blocks\": #3 blocks #1 blocks #2 blocks #3."
    );
    let part = |from, to| Edge {
        from,
        to,
        kind: "part-of".to_owned(),
    };
    let relation = type_of("part-of", &RELATION_TYPES).unwrap();
    let refused = check_relation(&part(3, 2), relation, &[part(3, 1)], &label).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "#3 already is part of #1: remove that first, a ticket has one parent."
    );
    let refused = type_of("follows", &RELATION_TYPES).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Unknown relation type \"follows\": use one of blocks, part-of, relates-to."
    );
}

fn custom() -> Vec<RelationType> {
    let base = RelationType {
        key: "",
        forward: "",
        inverse: "",
        directed: true,
        blocks_work: false,
        loops_allowed: false,
        single_parent: false,
        forge: None,
    };
    let mut types = RELATION_TYPES.to_vec();
    types.push(RelationType {
        key: "follows",
        forward: "follows",
        inverse: "is followed by",
        ..base.clone()
    });
    types.push(RelationType {
        key: "twin",
        forward: "twins",
        inverse: "twins",
        directed: false,
        loops_allowed: true,
        ..base.clone()
    });
    types.push(RelationType {
        key: "gates",
        forward: "gates",
        inverse: "is gated by",
        blocks_work: true,
        ..base.clone()
    });
    types.push(RelationType {
        key: "under",
        forward: "is under",
        inverse: "has",
        single_parent: true,
        ..base
    });
    types
}

#[test]
fn applies_the_rules_of_a_type_added_to_the_list() {
    let types = custom();
    let edge = |from, to, kind: &str| Edge {
        from,
        to,
        kind: kind.to_owned(),
    };
    let check = |new: &Edge, existing: &[Edge]| {
        check_relation(new, type_of(&new.kind, &types).unwrap(), existing, &label)
    };
    let refused = check(&edge(2, 1, "follows"), &[edge(1, 2, "follows")]).unwrap_err();
    assert!(refused.to_string().contains("loop of \"follows\""));
    assert_eq!(
        check(&edge(1, 2, "twin"), &[edge(1, 2, "twin")]),
        Ok(Presence::Present)
    );
    assert!(
        check(&edge(1, 3, "under"), &[edge(1, 2, "under")])
            .unwrap_err()
            .to_string()
            .contains("one parent")
    );
    assert_eq!(
        check(&edge(3, 2, "under"), &[edge(1, 2, "under")]),
        Ok(Presence::New)
    );
    assert_eq!(blocking_keys(&types), ["blocks", "gates"]);
    assert_eq!(blocking_keys(&RELATION_TYPES), ["blocks"]);
}

#[test]
fn mirrors_blocks_and_parts_into_the_forge_fields() {
    let forge = |key| type_of(key, &RELATION_TYPES).unwrap().forge;
    let blocks = forge("blocks").unwrap();
    assert_eq!(
        (blocks.field, blocks.ticket_is),
        (ForgeField::BlockedBy, TicketIs::To)
    );
    let part = forge("part-of").unwrap();
    assert_eq!(
        (part.field, part.ticket_is),
        (ForgeField::Parent, TicketIs::From)
    );
    assert!(forge("relates-to").is_none());
}

fn proposed(kind: RelationKind, ticket: i64) -> ProposedRelation {
    ProposedRelation {
        kind,
        ticket,
        reason: "because".to_owned(),
    }
}

#[test]
fn turns_a_proposal_into_an_edge() {
    assert_eq!(
        edge_json(&edge_of(RelationKind::BlockedBy, 5, 9)),
        json!({ "from": 9, "to": 5, "type": "blocks" })
    );
    assert_eq!(
        edge_json(&edge_of(RelationKind::PartOf, 5, 9)),
        json!({ "from": 5, "to": 9, "type": "part-of" })
    );
}

#[test]
fn names_every_proposed_relation_the_rules_refuse() {
    let item_of = |number: i64| (number != 99).then_some(number * 10);
    let label = |item: i64| format!("#{}", item / 10);
    let relations = [
        proposed(RelationKind::PartOf, 1),
        proposed(RelationKind::PartOf, 2),
        proposed(RelationKind::BlockedBy, 3),
        proposed(RelationKind::PartOf, 99),
        proposed(RelationKind::BlockedBy, 4),
    ];
    let mut edges = vec![Edge {
        from: 50,
        to: 40,
        kind: "blocks".to_owned(),
    }];
    let problems = refused_relations(50, &relations, &item_of, &mut edges, &label);
    let got: Vec<(&str, &str)> = problems
        .iter()
        .map(|p| (p.path.as_str(), p.message.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "relations.1.ticket",
                "#2: #5 already is part of #1: remove that first, a ticket has one parent. Fix or drop this relation."
            ),
            (
                "relations.4.ticket",
                "#4: That would close a loop of \"blocks\": #4 blocks #5 blocks #4. Fix or drop this relation."
            ),
        ]
    );
    assert_eq!(edges.len(), 3);
}

fn state(change: impl FnOnce(&mut State)) -> State {
    let mut state = State::default();
    change(&mut state);
    state
}

#[test]
fn derives_how_a_blocker_stands_from_its_record() {
    let open = state(|_| {});
    let discarded = state(|s| s.closed = Some(Closed::Discarded));
    let closed = state(|s| s.closed = Some(Closed::ClosedOnForge));
    let merged = state(|s| s.merged = true);
    let done = state(|s| s.stage = Stage::Done);
    assert_eq!(state_of(&open), Some(BlockerState::Open));
    assert_eq!(state_of(&discarded), Some(BlockerState::Discarded));
    assert_eq!(state_of(&closed), Some(BlockerState::Closed));
    assert_eq!(state_of(&merged), None);
    assert_eq!(state_of(&done), None);
    assert_eq!(
        blocker_of(7, true, Some(&closed)),
        Some(Blocker {
            number: 7,
            state: BlockerState::Closed
        })
    );
    assert_eq!(
        blocker_of(7, false, Some(&open)),
        Some(Blocker {
            number: 7,
            state: BlockerState::Open
        })
    );
    assert_eq!(
        blocker_of(7, true, None),
        Some(Blocker {
            number: 7,
            state: BlockerState::Open
        })
    );
    assert_eq!(blocker_of(7, false, None), None);
}

#[test]
fn counts_a_part_as_finished_when_done_closed_or_without_record_not_open() {
    let done = state(|s| s.stage = Stage::Done);
    let closed = state(|s| s.closed = Some(Closed::NotPlanned));
    let building = state(|s| s.stage = Stage::Build);
    assert!(part_finished(true, Some(&done)));
    assert!(part_finished(true, Some(&closed)));
    assert!(!part_finished(false, Some(&building)));
    assert!(part_finished(false, None));
    assert!(!part_finished(true, None));
    let part = |number, finished| Part {
        item_id: number,
        number,
        title: String::new(),
        open: true,
        stage: None,
        record_id: None,
        finished,
    };
    assert_eq!(
        parts_unfinished(&[part(4, true), part(5, false), part(6, false)]),
        [5, 6]
    );
}
