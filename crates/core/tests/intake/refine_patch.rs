use bauherr_core::events::MarkPart;
use bauherr_core::refine::{
    apply_brief_patch, changes_of, display_ref, parse_refine, part_of, ref_label, refs_of,
};
use serde_json::{Value, json};

use crate::support::{record, replay, thrown, to_json, vectors};

fn patch_of(patch: &Value) -> bauherr_core::refine::BriefPatch {
    let raw = json!({ "reply": "x", "status": "done", "patch": patch }).to_string();
    parse_refine(&raw).unwrap().patch
}

fn base() -> bauherr_core::record::schema::TicketRecord {
    record(&vectors("refine_record")[0])
}

#[test]
fn applies_a_patch_like_the_typescript() {
    replay("refine_patch", |row| {
        match apply_brief_patch(&base(), &patch_of(&row["args"][0])) {
            Ok(applied) => json!({
                "fields": to_json(&applied.fields),
                "marks": to_json(&applied.marks),
                "mockup": applied.mockup,
                "changes": changes_of(&applied.marks),
                "refs": refs_of(&applied.marks),
            }),
            Err(refused) => thrown(&refused),
        }
    });
}

#[test]
fn labels_and_places_a_reference_like_the_typescript() {
    replay("refine_refs", |row| {
        let args = row["args"].as_array().unwrap();
        if args.len() == 1 {
            let reference = args[0].as_str().unwrap();
            json!({ "label": ref_label(reference), "part": part_of(reference) })
        } else {
            let part = MarkPart::from_word(args[0].as_str().unwrap()).unwrap();
            json!({ "display": display_ref(part, args[1].as_str().unwrap()) })
        }
    });
}

#[test]
fn gives_an_added_criterion_the_next_id_even_after_a_removal() {
    let patch = patch_of(
        &json!({ "criteria": { "remove": ["c3"], "add": [{ "text": "New.", "verify": { "kind": "test", "how": "a test" } }] } }),
    );
    let applied = apply_brief_patch(&base(), &patch).unwrap();
    let ids: Vec<&str> = applied
        .fields
        .criteria
        .as_ref()
        .unwrap()
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(ids, ["c1", "c2", "c4"]);
    assert_eq!(changes_of(&applied.marks), ["Removed: C3", "Added: C4"]);
}

#[test]
fn numbers_plan_steps_after_removals() {
    let patch = patch_of(
        &json!({ "plan": { "change": [{ "n": 3, "text": "Three, changed." }], "remove": [1], "add": ["Four."] } }),
    );
    let applied = apply_brief_patch(&base(), &patch).unwrap();
    assert_eq!(
        applied.fields.plan.unwrap().steps,
        ["Cache rows.", "Three, changed.", "Four."]
    );
    assert_eq!(
        changes_of(&applied.marks),
        [
            "Removed: Plan step 1",
            "Changed: Plan step 2",
            "Added: Plan step 3"
        ]
    );
}

#[test]
fn does_nothing_for_an_empty_patch_or_a_goal_that_did_not_change() {
    let applied = apply_brief_patch(&base(), &patch_of(&json!({}))).unwrap();
    assert!(
        applied.marks.is_empty() && applied.mockup.is_none() && applied.fields.fields().is_empty()
    );
    let same = patch_of(&json!({ "goal": base().goal }));
    assert!(apply_brief_patch(&base(), &same).unwrap().marks.is_empty());
}

#[test]
fn refuses_a_criterion_or_an_item_that_does_not_exist() {
    for (patch, want) in [
        (
            json!({ "criteria": { "remove": ["c9"] } }),
            "c9 is not a criterion of this Brief: name an existing criterion.",
        ),
        (
            json!({ "criteria": { "change": [{ "id": "c9", "text": "x" }] } }),
            "c9 is not a criterion of this Brief: name an existing criterion.",
        ),
        (
            json!({ "plan": { "remove": [5] } }),
            "Item 5 of plan does not exist: name an existing item.",
        ),
        (
            json!({ "outOfScope": { "change": [{ "n": 3, "text": "x" }] } }),
            "Item 3 of out does not exist: name an existing item.",
        ),
    ] {
        assert_eq!(
            apply_brief_patch(&base(), &patch_of(&patch)).unwrap_err().0,
            want
        );
    }
}

#[test]
fn marks_a_new_mockup_and_hands_back_its_page() {
    let html = "<!doctype html><html></html>";
    let applied = apply_brief_patch(&base(), &patch_of(&json!({ "mockup": html }))).unwrap();
    assert_eq!(applied.mockup.as_deref(), Some(html));
    assert_eq!(changes_of(&applied.marks), ["Changed: Mockup"]);
    assert_eq!(refs_of(&applied.marks), ["mockups"]);
}
