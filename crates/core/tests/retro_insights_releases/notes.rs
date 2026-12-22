use bauherr_core::releases::edits::{
    ItemEdit, add_item, edit_item, referenced_in, remove_item, ticket_facts,
};
use bauherr_core::releases::notes::{
    Classified, Kind, MAX_FIXED, MAX_NEW, NoteItem, TicketFacts, classify, limit_notes,
    merge_notes, notes_from, notes_prompt, plain_notes,
};
use serde_json::{Value, json};

use crate::support::{strings, vectors};

fn facts_of(value: &Value) -> TicketFacts {
    TicketFacts {
        number: value["number"].as_i64().unwrap(),
        title: value["title"].as_str().unwrap().to_owned(),
        visible: value["visible"].as_bool().unwrap(),
        bug: value["bug"].as_bool().unwrap(),
        goal: value["goal"].as_str().unwrap().to_owned(),
        changes: strings(&value["changes"]),
        areas: strings(&value["areas"]),
        names: value["names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_i64().unwrap())
            .collect(),
    }
}

fn counter() -> impl FnMut() -> String {
    let mut next = 0;
    move || {
        next += 1;
        format!("id-{}", next - 1)
    }
}

fn without_ids(items: &[NoteItem]) -> Value {
    let mut value = serde_json::to_value(items).unwrap();
    for item in value.as_array_mut().unwrap() {
        item.as_object_mut().unwrap().remove("id");
    }
    value
}

fn classified_of(row: &Value) -> Classified {
    let tickets: Vec<TicketFacts> = row["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(facts_of)
        .collect();
    classify(&tickets)
}

#[test]
fn notes_answer_like_the_typescript() {
    for row in vectors("notes") {
        let name = row["name"].as_str().unwrap();
        let classified = classified_of(&row);
        let listed: Vec<Value> = classified
            .listed
            .iter()
            .map(|c| {
                json!({
                    "number": c.facts.number,
                    "area": c.area.name(),
                    "followUps": c.follow_ups,
                    "followUpChanges": c.follow_up_changes,
                })
            })
            .collect();
        assert_eq!(json!(listed), row["listed"], "{name} listed");
        assert_eq!(
            classified.internal,
            usize::try_from(row["internal"].as_u64().unwrap()).unwrap(),
            "{name}"
        );
        assert_eq!(
            without_ids(&plain_notes(&classified, &mut counter())),
            row["plain"],
            "{name} plain"
        );
        if classified.listed.is_empty() {
            assert!(row["prompt"].is_null());
        } else {
            let (system, user) = notes_prompt(&classified);
            assert_eq!(
                json!({"system": system, "user": user}),
                row["prompt"],
                "{name} prompt"
            );
        }
        for answer in row["answers"].as_array().unwrap() {
            let raw = answer["raw"].as_str().unwrap();
            let items = limit_notes(raw, &classified, &mut counter());
            let said = items.as_deref().map_or(Value::Null, without_ids);
            assert_eq!(said, answer["items"], "{name} answer {raw}");
        }
    }
}

fn fact(number: i64, bug: bool, visible: bool) -> TicketFacts {
    TicketFacts {
        number,
        title: format!("Show the report {number} to people"),
        visible,
        bug,
        goal: String::new(),
        changes: vec![format!("People see report {number} in the list.")],
        areas: vec![],
        names: vec![],
    }
}

fn kinds(items: &[NoteItem]) -> Vec<(Kind, Vec<i64>)> {
    items
        .iter()
        .map(|item| (item.kind, item.tickets.clone()))
        .collect()
}

#[test]
fn only_visible_changes_are_listed_and_the_rest_counted() {
    let classified = classify(&[
        fact(1, false, true),
        fact(2, false, false),
        fact(3, false, false),
        fact(4, false, true),
    ]);
    let numbers: Vec<i64> = classified.listed.iter().map(|c| c.facts.number).collect();
    assert_eq!((numbers, classified.internal), (vec![1, 4], 2));
    let none = classify(&[fact(5, false, false)]);
    assert!(notes_from(&none, Some("{\"items\":[]}"), &mut counter()).is_empty());
}

#[test]
fn over_long_answers_are_cut_to_the_limits() {
    let features: Vec<TicketFacts> = (1..=8).map(|n| fact(n, false, true)).collect();
    let fixes: Vec<TicketFacts> = (20..25).map(|n| fact(n, true, true)).collect();
    let classified = classify(&[features, fixes].concat());
    let long = (0..40)
        .map(|n| format!("word{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let entries: Vec<Value> = (1..=8)
        .map(|n| json!({"kind": "new", "title": "A very long title with far too many words", "text": long, "tickets": [n]}))
        .chain((20..25).map(|n| json!({"kind": "fixed", "title": "ignored", "text": long, "tickets": [n]})))
        .collect();
    let raw = json!({ "items": entries }).to_string();
    let items = limit_notes(&raw, &classified, &mut counter()).unwrap();
    assert_eq!(
        items.iter().filter(|i| i.kind == Kind::New).count(),
        MAX_NEW
    );
    assert_eq!(
        items.iter().filter(|i| i.kind == Kind::Fixed).count(),
        MAX_FIXED
    );
    for item in &items {
        assert!(item.text.split_whitespace().count() <= 20);
        match item.kind {
            Kind::New => assert!(
                (2..=4).contains(&item.title.as_deref().unwrap().split_whitespace().count())
            ),
            Kind::Fixed => assert!(item.title.is_none()),
        }
    }
}

#[test]
fn a_fix_naming_a_feature_of_the_release_stays_out_of_fixed() {
    let mut fix = fact(2, true, true);
    fix.names = vec![1];
    let classified = classify(&[fact(1, false, true), fix, fact(3, true, true)]);
    let listed: Vec<i64> = classified.listed.iter().map(|c| c.facts.number).collect();
    assert_eq!(listed, [1, 3]);
    assert_eq!(classified.listed[0].follow_ups, [2]);
    let plain = notes_from(&classified, None, &mut counter());
    assert_eq!(
        kinds(&plain),
        [(Kind::New, vec![1, 2]), (Kind::Fixed, vec![3])]
    );
}

#[test]
fn unusable_answers_fall_back_to_the_plain_list() {
    let classified = classify(&[fact(1, false, true), fact(2, true, true)]);
    let plain = without_ids(&plain_notes(&classified, &mut counter()));
    for answer in [
        None,
        Some("this is not json {"),
        Some("{\"items\":[]}"),
        Some("{\"items\":[{\"kind\":\"new\",\"text\":\"\",\"tickets\":[999]}]}"),
    ] {
        assert_eq!(
            without_ids(&notes_from(&classified, answer, &mut counter())),
            plain,
            "{answer:?}"
        );
    }
}

#[test]
fn a_ticket_cut_from_a_mixed_item_gets_its_own_item() {
    let classified = classify(&[fact(1, false, true), fact(2, true, true)]);
    let raw = json!({"items": [{"kind": "new", "area": "Tickets", "title": "Reports and fix", "text": "Both.", "tickets": [1, 2]}]}).to_string();
    let items = limit_notes(&raw, &classified, &mut counter()).unwrap();
    assert_eq!(
        kinds(&items),
        [(Kind::New, vec![1]), (Kind::Fixed, vec![2])]
    );
}

#[test]
fn a_rewrite_keeps_edited_added_and_removed_items_of_the_release() {
    for row in vectors("merge") {
        let existing: Vec<NoteItem> = serde_json::from_value(row["existing"].clone()).unwrap();
        let fresh: Vec<NoteItem> = serde_json::from_value(row["fresh"].clone()).unwrap();
        let release: Vec<i64> = row["release"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_i64().unwrap())
            .collect();
        let merged = merge_notes(&existing, fresh, &release);
        assert_eq!(
            serde_json::to_value(&merged).unwrap(),
            row["merged"],
            "{row}"
        );
    }
}

fn item(id: &str, kind: Kind, tickets: &[i64]) -> NoteItem {
    serde_json::from_value(json!({
        "id": id, "kind": if kind == Kind::New { "new" } else { "fixed" }, "area": "Tickets",
        "title": if kind == Kind::New { json!("A title") } else { Value::Null },
        "text": "Text.", "tickets": tickets, "edited": false, "added": false, "removed": false
    }))
    .unwrap()
}

fn edit(title: &str, text: &str, area: &str) -> ItemEdit {
    ItemEdit {
        title: title.to_owned(),
        text: text.to_owned(),
        area: area.to_owned(),
    }
}

#[test]
fn an_edited_title_needs_two_words() {
    let items = [item("a", Kind::New, &[1])];
    let rejected = edit_item(&items, "a", &edit("Docs", "You own them.", "Memory"));
    assert_eq!(rejected, items);
    let accepted = edit_item(&items, "a", &edit("Memory docs", "you own them", "Memory"));
    assert_eq!(accepted[0].title.as_deref(), Some("Memory docs"));
    assert_eq!(accepted[0].text, "You own them.");
    assert!(accepted[0].edited);
    let nothing = edit_item(&items, "a", &edit("Memory docs", "  ", "Memory"));
    assert_eq!(nothing, items);
}

#[test]
fn an_unknown_area_of_an_edit_is_the_factory() {
    let items = [item("a", Kind::Fixed, &[1])];
    let edited = edit_item(&items, "a", &edit("ignored", "Works again", "Nonsense"));
    assert_eq!(edited[0].area.name(), "Factory");
    assert_eq!(edited[0].title, None);
}

#[test]
fn an_added_item_is_ignored_without_text_or_title_and_is_deleted_when_removed() {
    let items = [item("a", Kind::New, &[1])];
    let mut ids = counter();
    assert_eq!(
        add_item(
            &items,
            Kind::Fixed,
            &edit("", "", "Settings"),
            &[1],
            &mut ids
        ),
        items
    );
    assert_eq!(
        add_item(
            &items,
            Kind::New,
            &edit("", "Text here", "Settings"),
            &[1],
            &mut ids
        ),
        items
    );
    let added = add_item(
        &items,
        Kind::Fixed,
        &edit("", "Sign-in works again", "Settings"),
        &[1, 2],
        &mut ids,
    );
    assert_eq!(added.len(), 2);
    let new = &added[1];
    assert_eq!(
        (new.id.as_str(), new.text.as_str(), new.tickets.clone()),
        ("id-0", "Sign-in works again.", vec![1, 2])
    );
    assert!(new.added && !new.edited && !new.removed);
    let removed = remove_item(&added, "id-0");
    assert_eq!(removed, items);
    let marked = remove_item(&items, "a");
    assert!(marked[0].removed);
}

#[test]
fn a_reference_with_a_repository_does_not_name_a_ticket() {
    assert_eq!(
        referenced_in(2, &["Same bug as other/repo#1"]),
        Vec::<i64>::new()
    );
    assert_eq!(
        referenced_in(2, &["Same bug as other/repo#1 and fixes #1"]),
        [1]
    );
    assert_eq!(referenced_in(2, &["see #3, #3 and #2", "a#4 (#5)"]), [3, 5]);
}

#[test]
fn ticket_facts_read_the_record_and_fall_back_to_nothing() {
    let data = json!({
        "type": "bug", "goal": "Fix it, see #7",
        "risk": {"areas": ["release"]},
        "relations": [{"ticket": 1}, {"ticket": 7}],
        "result": {"changes": [{"text": "Works.", "tag": "visible"}, {"text": "Hidden.", "tag": "internal"}]},
    });
    let facts = ticket_facts(
        2,
        "Fix reports",
        true,
        Some(&data),
        Some("Same bug as #1 and #9"),
    );
    assert!(facts.bug);
    assert_eq!(facts.changes, ["Works."]);
    assert_eq!(facts.areas, ["release"]);
    assert_eq!(facts.names, [1, 7, 9]);
    let broken = ticket_facts(2, "t", true, Some(&json!({"type": 5})), None);
    assert!(!broken.bug && broken.changes.is_empty() && broken.goal.is_empty());
    assert_eq!(
        ticket_facts(2, "t", false, None, None).names,
        Vec::<i64>::new()
    );
}
