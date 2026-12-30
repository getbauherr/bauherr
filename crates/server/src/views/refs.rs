//! `#N` and `!N` mentions resolved to the Tickets they name.

use std::collections::BTreeMap;

use bauherr_core::events::Stage;
use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgExecutor, Row};
use ts_rs::TS;

use super::sql::live_sql;
use crate::store::word_of;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketRef {
    pub record_id: i64,
    pub number: i64,
    pub title: String,
    pub stage: Stage,
}

/// The mention sigil: `#` for issues, `!` for GitLab merge requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sigil {
    Hash,
    Bang,
}

impl Sigil {
    const fn as_char(self) -> char {
        match self {
            Self::Hash => '#',
            Self::Bang => '!',
        }
    }
}

/// Every Ticket of a Workspace by record id and by `repo#number` (or `repo!number`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketRefsView {
    pub by_id: BTreeMap<String, TicketRef>,
    pub by_mention: BTreeMap<String, TicketRef>,
}

impl TicketRefsView {
    pub fn resolve(&self, repo: &str, number: i64, sigil: Sigil) -> Option<&TicketRef> {
        self.by_mention.get(&mention_key(repo, number, sigil))
    }
}

fn mention_key(repo: &str, number: i64, sigil: Sigil) -> String {
    format!("{repo}{}{number}", sigil.as_char())
}

struct RefRow {
    id: i64,
    repo: String,
    number: i64,
    source_number: i64,
    title: Option<String>,
    stage: Stage,
    via_pull: bool,
    gitlab: bool,
}

impl FromRow<'_, PgRow> for RefRow {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            id: row.try_get("id")?,
            repo: row.try_get("repo")?,
            number: row.try_get("number")?,
            source_number: row.try_get("source_number")?,
            title: row.try_get("title")?,
            stage: word_of(row, "stage", Stage::from_word)?,
            via_pull: row.try_get("via_pull")?,
            gitlab: row.try_get::<String, _>("forge")? == "gitlab",
        })
    }
}

/// The Tickets of the Workspace by id and mention, one statement. A pull request that closes a Ticket
/// resolves to it, on GitLab only with `!`; a direct number wins over a pull request with the same key.
pub async fn load_ticket_refs(
    db: impl PgExecutor<'_>,
    workspace: i64,
) -> sqlx::Result<TicketRefsView> {
    let rows: Vec<RefRow> = sqlx::query_as(concat!(
        "SELECT * FROM ( \
           SELECT r.id, r.source_repo AS repo, r.source_number::bigint AS number, \
             r.source_number::bigint AS source_number, i.title, \
             CASE WHEN ",
        live_sql!(),
        " THEN r.stage ELSE 'done' END AS stage, false AS via_pull, r.source_forge AS forge \
           FROM records r \
           LEFT JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
             AND i.number = r.source_number \
           WHERE r.workspace_id = $1 \
           UNION ALL \
           SELECT r.id, pr.repo, pr.number::bigint, r.source_number::bigint, i.title, \
             CASE WHEN ",
        live_sql!(),
        " THEN r.stage ELSE 'done' END AS stage, true AS via_pull, r.source_forge AS forge \
           FROM mirror_items pr \
           CROSS JOIN LATERAL jsonb_array_elements_text(pr.closes) AS closed(value) \
           JOIN records r ON r.workspace_id = pr.workspace_id AND r.source_repo = pr.repo \
             AND r.source_number = closed.value::numeric \
           LEFT JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
             AND i.number = r.source_number \
           WHERE pr.workspace_id = $1 AND pr.kind = 'pr' AND pr.gone_at IS NULL \
             AND jsonb_typeof(pr.closes) = 'array' \
         ) refs ORDER BY via_pull, id, repo, number"
    ))
    .bind(workspace)
    .fetch_all(db)
    .await?;
    let mut refs = TicketRefsView::default();
    for row in rows {
        let ticket = TicketRef {
            record_id: row.id,
            number: row.source_number,
            title: row
                .title
                .unwrap_or_else(|| format!("#{}", row.source_number)),
            stage: row.stage,
        };
        let sigil = if row.via_pull && row.gitlab {
            Sigil::Bang
        } else {
            Sigil::Hash
        };
        let key = mention_key(&row.repo, row.number, sigil);
        if !row.via_pull {
            refs.by_id.insert(row.id.to_string(), ticket.clone());
        }
        refs.by_mention.entry(key).or_insert(ticket);
    }
    Ok(refs)
}
