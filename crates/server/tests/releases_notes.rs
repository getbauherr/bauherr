#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod readiness_support;
mod releases_support;
mod writer_support;

use bauherr_core::releases::edits::ItemEdit;
use bauherr_core::releases::notes::{Kind, NoteItem};
use bauherr_server::releases::{
    MergedTicket, NotesAt, UNRELEASED, add_item, edit_item, read_notes, remove_item, ticket_facts,
    write_notes_for,
};
use bauherr_server::state::Tier;
use common::{NewRecord, at, record};
use releases_support::{NOW, Rig};
use serde_json::json;
use sqlx::PgPool;

struct Notes {
    rig: Rig,
}

impl Notes {
    async fn new(pool: PgPool) -> Self {
        let rig = Rig::new(pool).await;
        Self { rig }
    }

    fn at(&self) -> NotesAt<'static> {
        NotesAt {
            workspace: self.rig.world.workspace,
            product: self.rig.world.product,
            version: UNRELEASED,
        }
    }

    async fn ticket(&self, number: i32, title: &str, kind: &str, visible: bool) -> MergedTicket {
        let tag = if visible { "visible" } else { "internal" };
        let change = json!({ "text": format!("{title} works."), "tag": tag });
        let new = NewRecord {
            number,
            stage: "ship",
            waiting_on: "nobody",
            data: json!({ "type": kind, "goal": title, "result": { "changes": [change] } }),
            events: &[],
        };
        MergedTicket {
            record_id: record(&self.rig.app.pool, &self.rig.world, at(NOW), new).await,
            number: i64::from(number),
            title: title.to_owned(),
            merged_at: "2026-11-25T10:00:00.000Z".to_owned(),
            visible,
            breaking: false,
            accepted_at: None,
        }
    }

    async fn change(&self, number: i32, title: &str) -> MergedTicket {
        self.ticket(number, title, "change", true).await
    }

    async fn write(&self, tickets: &[MergedTicket]) {
        let llm = self.rig.app.llm.as_ref();
        write_notes_for(&self.rig.app.pool, llm, &self.at(), tickets)
            .await
            .unwrap();
    }

    async fn read(&self) -> Vec<NoteItem> {
        let stored = read_notes(&self.rig.app.pool, self.at().product, UNRELEASED);
        stored
            .await
            .unwrap()
            .map(|notes| notes.items)
            .unwrap_or_default()
    }

    async fn edit(&self, id: &str, title: &str, text: &str) {
        let edit = edit_of(title, text, "Memory");
        edit_item(&self.rig.app.pool, &self.at(), id, &edit)
            .await
            .unwrap();
    }

    async fn add(&self, text: &str, release: &[i64]) {
        let edit = edit_of("", text, "Settings");
        add_item(&self.rig.app.pool, &self.at(), Kind::Fixed, &edit, release)
            .await
            .unwrap();
    }
}

fn edit_of(title: &str, text: &str, area: &str) -> ItemEdit {
    ItemEdit {
        title: title.to_owned(),
        text: text.to_owned(),
        area: area.to_owned(),
    }
}

fn of_ticket(items: &[NoteItem], number: i64) -> usize {
    let generated = items.iter().filter(|item| !item.removed && !item.added);
    generated
        .filter(|item| item.tickets.contains(&number))
        .count()
}

#[sqlx::test]
async fn what_the_owner_edited_added_and_removed_stays_when_the_notes_are_written_again(
    pool: PgPool,
) {
    let notes = Notes::new(pool).await;
    let mut tickets = vec![
        notes.change(1, "Memory as documents").await,
        notes.change(2, "Plans as pictures").await,
        notes.change(3, "Repository check").await,
    ];
    notes.write(&tickets).await;
    let written = notes.read().await;
    assert_eq!(written.len(), 3);
    let (one, two) = (&written[0], &written[1]);
    notes
        .edit(
            &one.id,
            "Memory documents",
            "You own the three memory documents.",
        )
        .await;
    remove_item(&notes.rig.app.pool, &notes.at(), &two.id)
        .await
        .unwrap();
    notes
        .add("Sign-in works again after a reset.", &[1, 2, 3])
        .await;
    tickets.push(notes.change(4, "Release notes for people").await);
    notes.write(&tickets).await;
    let after = notes.read().await;
    let edited = after.iter().find(|item| item.id == one.id).unwrap();
    assert_eq!(
        (edited.text.as_str(), edited.removed),
        ("You own the three memory documents.", false)
    );
    let added = "Sign-in works again after a reset.";
    assert!(
        after
            .iter()
            .any(|item| item.added && !item.removed && item.text == added)
    );
    assert!(after.iter().any(|item| item.id == two.id && item.removed));
    let counts = [1, 2, 3, 4].map(|number| of_ticket(&after, number));
    assert_eq!(counts, [1, 0, 1, 1]);
}

#[sqlx::test]
async fn a_release_of_internal_changes_stores_no_item_counts_them_and_asks_no_model(pool: PgPool) {
    let notes = Notes::new(pool).await;
    let internal = notes.ticket(1, "Rename a module", "chore", false).await;
    notes.write(&[internal]).await;
    let stored = read_notes(&notes.rig.app.pool, notes.at().product, UNRELEASED);
    let stored = stored.await.unwrap().unwrap();
    assert_eq!((stored.items.len(), stored.internal), (0, 1));
    assert_eq!(notes.rig.app.llm.calls(), []);
}

#[sqlx::test]
async fn the_model_words_the_notes_and_a_plain_list_stands_in_when_it_fails(pool: PgPool) {
    let notes = Notes::new(pool).await;
    let tickets = [notes.change(1, "Memory as documents").await];
    notes.write(&tickets).await;
    assert_eq!(notes.read().await[0].text, "Memory as documents works.");
    let answer = json!({ "items": [{
        "kind": "new",
        "area": "Memory",
        "title": "Memory you can read",
        "text": "You read and change what the factory remembers.",
        "tickets": [1],
    }] });
    notes.rig.app.llm.answer(answer.to_string());
    notes.write(&tickets).await;
    let worded = notes.read().await;
    assert_eq!(worded.len(), 1);
    assert_eq!(worded[0].title.as_deref(), Some("Memory you can read"));
    assert_eq!(
        worded[0].text,
        "You read and change what the factory remembers."
    );
    let calls = notes.rig.app.llm.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[1].workspace_id, calls[1].tier),
        (notes.rig.world.workspace, Tier::Standard)
    );
    assert!(
        calls[1]
            .system
            .starts_with("You write release notes for the people who use a product")
    );
    assert!(calls[1].turns[0].content.contains("Memory as documents"));
}

#[sqlx::test]
async fn an_edited_title_shorter_than_two_words_is_refused(pool: PgPool) {
    let notes = Notes::new(pool).await;
    notes
        .write(&[notes.change(1, "Memory as documents").await])
        .await;
    let one = notes.read().await.remove(0);
    notes.edit(&one.id, "Docs", "You own them.").await;
    assert_eq!(notes.read().await[0].title, one.title);
    notes.edit(&one.id, "Memory docs", "You own them.").await;
    assert_eq!(notes.read().await[0].title.as_deref(), Some("Memory docs"));
}

#[sqlx::test]
async fn a_reference_into_another_repository_does_not_fold_a_fix_into_a_feature(pool: PgPool) {
    let notes = Notes::new(pool).await;
    let tickets = [
        notes.change(1, "Show reports").await,
        notes.ticket(2, "Fix reports", "bug", true).await,
    ];
    notes
        .rig
        .item(2, "issue", "Fix reports", "closed", None, &[])
        .await;
    for (body, names) in [
        ("Same bug as other/repo#1", vec![]),
        ("Same bug as other/repo#1 and fixes #1", vec![1]),
    ] {
        sqlx::query("UPDATE mirror_items SET body = $1")
            .bind(body)
            .execute(&notes.rig.app.pool)
            .await
            .unwrap();
        let facts = ticket_facts(&notes.rig.app.pool, &tickets).await.unwrap();
        assert_eq!(facts[1].names, names, "{body}");
    }
}

#[sqlx::test]
async fn an_added_item_does_not_carry_into_the_next_release(pool: PgPool) {
    let notes = Notes::new(pool).await;
    notes
        .write(&[notes.change(1, "Memory as documents").await])
        .await;
    notes.add("Sign-in works again.", &[1]).await;
    notes
        .write(&[notes.change(9, "Plans as pictures").await])
        .await;
    let texts: Vec<String> = notes
        .read()
        .await
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(texts, ["Plans as pictures works."]);
}

#[sqlx::test]
async fn nothing_is_edited_added_or_removed_before_notes_are_stored(pool: PgPool) {
    let notes = Notes::new(pool).await;
    notes.edit("none", "Memory docs", "You own them.").await;
    notes.add("Sign-in works again.", &[1]).await;
    remove_item(&notes.rig.app.pool, &notes.at(), "none")
        .await
        .unwrap();
    let stored = read_notes(&notes.rig.app.pool, notes.at().product, UNRELEASED);
    assert_eq!(stored.await.unwrap(), None);
}
