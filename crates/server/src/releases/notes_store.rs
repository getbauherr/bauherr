//! The stored release notes of a Product, one row per version; `unreleased` holds what the next release
//! will say.

use bauherr_core::releases::edits::{self, ItemEdit};
use bauherr_core::releases::notes::{
    Kind, NoteItem, TicketFacts, classify, merge_notes, notes_from, notes_prompt,
};
use bauherr_core::views::iso::iso;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor, PgPool};
use ts_rs::TS;

use super::ReleaseError;
use super::merged::MergedTicket;
use crate::state::{ChatRole, ChatTurn, Llm, Tier};

/// The version of the notes that are not released yet.
pub const UNRELEASED: &str = "unreleased";

/// The notes of one version of a Product.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotesAt<'a> {
    pub workspace: i64,
    pub product: i64,
    pub version: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct StoredNotes {
    pub items: Vec<NoteItem>,
    /// How many changes of the release users do not see.
    pub internal: i64,
    pub generated_at: String,
}

struct Ids(u128);

impl Ids {
    fn new() -> Result<Self, ReleaseError> {
        let mut seed = [0u8; 16];
        getrandom::fill(&mut seed).map_err(|_| ReleaseError::NoRandom)?;
        Ok(Self(u128::from_be_bytes(seed)))
    }

    fn next(&mut self) -> String {
        let id = (self.0 & !(0xf << 76) & !(0x3 << 62)) | (0x4 << 76) | (0x2 << 62);
        self.0 = self.0.wrapping_add(1);
        let hex = format!("{id:032x}");
        format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        )
    }
}

#[derive(FromRow)]
struct FactsRow {
    id: i64,
    data: Value,
    body: Option<String>,
}

/// What the notes know of each merged Ticket: its record and the text of its issue.
pub async fn ticket_facts(
    db: impl PgExecutor<'_>,
    tickets: &[MergedTicket],
) -> sqlx::Result<Vec<TicketFacts>> {
    if tickets.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = tickets.iter().map(|ticket| ticket.record_id).collect();
    let rows: Vec<FactsRow> = sqlx::query_as(
        "SELECT r.id, r.data, t.body FROM records r \
         LEFT JOIN mirror_items t ON t.workspace_id = r.workspace_id AND t.repo = r.source_repo \
           AND t.number = r.source_number AND t.kind = 'issue' \
         WHERE r.id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    Ok(tickets
        .iter()
        .map(|ticket| {
            let row = rows.iter().find(|row| row.id == ticket.record_id);
            edits::ticket_facts(
                ticket.number,
                &ticket.title,
                ticket.visible,
                row.map(|row| &row.data),
                row.and_then(|row| row.body.as_deref()),
            )
        })
        .collect())
}

/// The stored notes of a version; an item that does not read is left out.
pub async fn read_notes(
    db: impl PgExecutor<'_>,
    product: i64,
    version: &str,
) -> sqlx::Result<Option<StoredNotes>> {
    let row: Option<(Json<Vec<Value>>, i32, DateTime<Utc>)> = sqlx::query_as(
        "SELECT items, internal_count, generated_at FROM release_notes WHERE product_id = $1 AND version = $2",
    )
    .bind(product)
    .bind(version)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(items, internal, generated_at)| StoredNotes {
        items: items
            .0
            .into_iter()
            .filter_map(|entry| serde_json::from_value(entry).ok())
            .collect(),
        internal: i64::from(internal),
        generated_at: iso(&generated_at),
    }))
}

async fn write_notes(
    db: impl PgExecutor<'_>,
    at: &NotesAt<'_>,
    items: &[NoteItem],
    internal: i64,
    regenerated: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO release_notes (workspace_id, product_id, version, items, internal_count, generated_at) \
         VALUES ($1, $2, $3, $4, $5, now()) \
         ON CONFLICT (product_id, version) DO UPDATE SET items = EXCLUDED.items, \
           internal_count = EXCLUDED.internal_count, updated_at = now(), \
           generated_at = CASE WHEN $6 THEN now() ELSE release_notes.generated_at END",
    )
    .bind(at.workspace)
    .bind(at.product)
    .bind(at.version)
    .bind(Json(items))
    .bind(i32::try_from(internal).unwrap_or(i32::MAX))
    .bind(regenerated)
    .execute(db)
    .await?;
    Ok(())
}

/// Writes the notes of a version for `tickets`: the model words them, a plain list stands in when it fails,
/// and what the owner edited, added or removed for a Ticket of the release stays.
///
/// # Errors
///
/// A database error, or no random source for the ids of new items.
pub async fn write_notes_for(
    pool: &PgPool,
    llm: &dyn Llm,
    at: &NotesAt<'_>,
    tickets: &[MergedTicket],
) -> Result<(), ReleaseError> {
    let classified = classify(&ticket_facts(pool, tickets).await?);
    let answer = if classified.listed.is_empty() {
        None
    } else {
        let (system, user) = notes_prompt(&classified);
        let turn = ChatTurn {
            role: ChatRole::User,
            content: user,
        };
        llm.complete(at.workspace, Tier::Standard, &system, &[turn])
            .await
            .ok()
    };
    let mut ids = Ids::new()?;
    let fresh = notes_from(&classified, answer.as_deref(), &mut || ids.next());
    let existing = read_notes(pool, at.product, at.version).await?;
    let release: Vec<i64> = tickets.iter().map(|ticket| ticket.number).collect();
    let items = merge_notes(
        existing.as_ref().map_or(&[], |notes| &notes.items),
        fresh,
        &release,
    );
    let internal = i64::try_from(classified.internal).unwrap_or(i64::MAX);
    Ok(write_notes(pool, at, &items, internal, true).await?)
}

async fn change(
    pool: &PgPool,
    at: &NotesAt<'_>,
    apply: impl FnOnce(&[NoteItem]) -> Vec<NoteItem>,
) -> sqlx::Result<()> {
    let Some(stored) = read_notes(pool, at.product, at.version).await? else {
        return Ok(());
    };
    write_notes(pool, at, &apply(&stored.items), stored.internal, false).await
}

/// Rewrites one item with the owner's words. Nothing happens without stored notes.
pub async fn edit_item(
    pool: &PgPool,
    at: &NotesAt<'_>,
    id: &str,
    edit: &ItemEdit,
) -> sqlx::Result<()> {
    change(pool, at, |items| edits::edit_item(items, id, edit)).await
}

/// Adds an item of the owner for the Tickets `release`. Nothing happens without stored notes.
///
/// # Errors
///
/// A database error, or no random source for the id.
pub async fn add_item(
    pool: &PgPool,
    at: &NotesAt<'_>,
    kind: Kind,
    edit: &ItemEdit,
    release: &[i64],
) -> Result<(), ReleaseError> {
    let mut ids = Ids::new()?;
    let apply =
        |items: &[NoteItem]| edits::add_item(items, kind, edit, release, &mut || ids.next());
    Ok(change(pool, at, apply).await?)
}

/// Removes an item the owner added; a generated one stays, marked removed.
pub async fn remove_item(pool: &PgPool, at: &NotesAt<'_>, id: &str) -> sqlx::Result<()> {
    change(pool, at, |items| edits::remove_item(items, id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_have_the_form_of_a_random_uuid_and_differ() {
        let mut ids = Ids(u128::MAX);
        let (first, second) = (ids.next(), ids.next());
        assert_eq!(first, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(second, "00000000-0000-4000-8000-000000000000");
    }
}
