use bauherr_core::refine::{RefinementView, change_sentence, chip_labels, refinement_of};
use serde_json::{Value, json};

use crate::support::{replay, stored, to_json, vectors};

pub fn view_of(row: usize) -> RefinementView {
    let events: Vec<_> = vectors("refine_view")[row]["args"][0]
        .as_array()
        .unwrap()
        .iter()
        .map(stored)
        .collect();
    refinement_of(&events)
}

#[test]
fn projects_the_chat_like_the_typescript() {
    replay("refine_view", |row| {
        let events: Vec<_> = row["args"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(stored)
            .collect();
        to_json(&refinement_of(&events))
    });
}

#[test]
fn forgets_a_failed_turn_once_a_later_turn_answers_the_same_source() {
    let view = view_of(2);
    let failed: Vec<i64> = view.failed.iter().map(|f| f.id).collect();
    assert_eq!(failed, [3]);
    assert_eq!(view.pins.iter().map(|p| p.n).collect::<Vec<_>>(), [1]);
}

#[test]
fn shows_only_the_chat_since_the_brief_was_last_sent_back() {
    let view = view_of(3);
    assert_eq!(view.turns.len(), 1);
    assert!(view.failed.is_empty());
    assert_eq!(view.topics, Some(vec!["t7".to_owned()]));
    assert!(view.pins.is_empty());
}

#[test]
fn takes_marks_and_topics_from_the_last_turn_and_joins_the_changes_once() {
    let view = view_of(1);
    assert_eq!(view.topics, Some(vec![]));
    assert_eq!(
        view.changes,
        ["Changed: Goal", "Added: C1", "Removed: Plan step 2"]
    );
}

#[test]
fn has_no_topics_before_the_first_turn() {
    assert_eq!(view_of(0), RefinementView::default());
    assert_eq!(to_json(&view_of(0))["topics"], Value::Null);
}

#[test]
fn counts_what_changed_since_the_first_draft() {
    replay("change_sentence", |row| {
        let changes: Vec<String> = row["args"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().to_owned())
            .collect();
        json!(change_sentence(&changes))
    });
}

#[test]
fn labels_the_chips_of_a_turn() {
    replay("chips", |row| {
        let refs: Vec<String> = row["args"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap().to_owned())
            .collect();
        to_json(&chip_labels(&refs))
    });
}
