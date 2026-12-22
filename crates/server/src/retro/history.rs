//! What happened to the tickets of a Retro, and the instruction files of its repository.

use std::collections::{BTreeMap, HashMap};

use bauherr_core::retro::history::{INSTRUCTION_FILES, NOTE_KINDS, file_excerpt, note_of};
use bauherr_core::retro::prompt::TicketNote;
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

use crate::state::Forges;

/// The titles of the tickets' issues in the Mirror, by record id.
pub async fn ticket_titles(
    db: impl PgExecutor<'_>,
    record_ids: &[i64],
) -> sqlx::Result<HashMap<i64, String>> {
    if record_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT r.id, i.title FROM records r
         JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo
           AND i.number = r.source_number
         WHERE r.id = ANY($1)",
    )
    .bind(record_ids)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// How many runs the tickets had.
pub async fn run_count(db: impl PgExecutor<'_>, record_ids: &[i64]) -> sqlx::Result<i64> {
    if record_ids.is_empty() {
        return Ok(0);
    }
    sqlx::query_scalar("SELECT count(*) FROM stage_runs WHERE record_id = ANY($1)")
        .bind(record_ids)
        .fetch_one(db)
        .await
}

#[derive(FromRow)]
struct NoteRow {
    record_id: i64,
    #[sqlx(rename = "type")]
    kind: String,
    data: Value,
}

/// The words of the events that tell why a ticket went wrong, in the order they happened.
pub async fn ticket_notes(
    db: impl PgExecutor<'_>,
    record_ids: &[i64],
) -> sqlx::Result<Vec<TicketNote>> {
    if record_ids.is_empty() {
        return Ok(Vec::new());
    }
    let kinds: Vec<&str> = NOTE_KINDS.to_vec();
    let rows: Vec<NoteRow> = sqlx::query_as(
        "SELECT record_id, type, data FROM events WHERE record_id = ANY($1) AND type = ANY($2) ORDER BY id",
    )
    .bind(record_ids)
    .bind(kinds)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TicketNote {
            record_id: row.record_id,
            kind: row.kind,
            note: note_of(&row.data),
        })
        .collect())
}

#[derive(FromRow)]
struct Source {
    repo: String,
    connection_id: i64,
}

/// The first repository of the Product and the Connection it is read through.
pub(super) async fn product_source(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
) -> sqlx::Result<Option<(String, i64)>> {
    let source: Option<Source> = sqlx::query_as(
        "SELECT s.repo, s.connection_id FROM products p JOIN ticket_sources s ON s.product_id = p.id
         WHERE p.id = $1 AND p.workspace_id = $2 ORDER BY s.id LIMIT 1",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(db)
    .await?;
    Ok(source.map(|source| (source.repo, source.connection_id)))
}

/// AGENTS.md and CLAUDE.md of the Product's repository, each cut to 4000 units. A file that cannot be
/// read is left out, and so is everything when the repository cannot be reached.
pub async fn instruction_files(
    db: impl PgExecutor<'_>,
    forges: &dyn Forges,
    workspace: i64,
    product: i64,
) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let Ok(Some((repo, connection))) = product_source(db, workspace, product).await else {
        return files;
    };
    let Ok(forge) = forges.forge(connection).await else {
        return files;
    };
    for path in INSTRUCTION_FILES {
        if let Ok(content) = forge.get_file(&repo, path, None).await {
            files.insert(path.to_owned(), file_excerpt(&content).to_owned());
        }
    }
    files
}
