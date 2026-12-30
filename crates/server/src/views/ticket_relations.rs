//! The relations of one ticket by group, the epic parts it has, and the search for tickets to relate it to.

use bauherr_core::limits::js_trim;
use serde::Serialize;
use sqlx::{FromRow, PgConnection, PgExecutor};
use ts_rs::TS;

use super::relations::stage_word;
use crate::relations::parts::parts_of;
use crate::store::Result;

const SEARCH_LIMIT: i64 = 20;

/// A ticket on the other end of a relation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "RelatedItem")]
pub struct RelatedItem {
    pub item_id: i64,
    pub number: i64,
    pub title: String,
    pub stage: String,
    pub open: bool,
    pub record_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PartTicket {
    pub item_id: i64,
    pub number: i64,
    pub title: String,
    pub stage: String,
    pub open: bool,
    pub record_id: Option<i64>,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, TS)]
#[ts(export)]
pub struct RelationGroups {
    #[serde(rename = "part-of")]
    #[ts(rename = "part-of")]
    pub part_of: Vec<RelatedItem>,
    #[serde(rename = "blocked-by")]
    #[ts(rename = "blocked-by")]
    pub blocked_by: Vec<RelatedItem>,
    pub blocks: Vec<RelatedItem>,
    #[serde(rename = "relates-to")]
    #[ts(rename = "relates-to")]
    pub relates_to: Vec<RelatedItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TicketParts {
    pub done: i64,
    pub total: i64,
    pub tickets: Vec<PartTicket>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketRelations {
    pub item_id: i64,
    pub groups: RelationGroups,
    pub parts: TicketParts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Candidate {
    pub item_id: i64,
    pub number: i64,
    pub title: String,
}

#[derive(FromRow)]
struct RelatedRow {
    grp: String,
    id: i64,
    number: i32,
    title: String,
    state: String,
    gone: bool,
    record: Option<i64>,
    stage: Option<String>,
}

/// The mirror issue of a record of the Workspace.
pub async fn item_of_record(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT m.id FROM records r \
         JOIN mirror_items m ON m.workspace_id = r.workspace_id AND m.repo = r.source_repo \
           AND m.number = r.source_number AND m.kind = 'issue' \
         WHERE r.id = $1 AND r.workspace_id = $2",
    )
    .bind(record_id)
    .bind(workspace)
    .fetch_optional(db)
    .await
}

/// The record of a mirror item.
pub async fn record_of_item(db: impl PgExecutor<'_>, item: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT r.id FROM mirror_items m \
         JOIN records r ON r.workspace_id = m.workspace_id AND r.source_repo = m.repo \
           AND r.source_number = m.number \
         WHERE m.id = $1",
    )
    .bind(item)
    .fetch_optional(db)
    .await
}

/// The relations of the ticket in four groups and the parts it has; `None` when the ticket has no mirror
/// issue in the Workspace.
pub async fn load_ticket_relations(
    db: &mut PgConnection,
    workspace: i64,
    record_id: i64,
) -> Result<Option<TicketRelations>> {
    let Some(item_id) = item_of_record(&mut *db, workspace, record_id).await? else {
        return Ok(None);
    };
    let rows: Vec<RelatedRow> = sqlx::query_as(
        "SELECT e.grp, o.id, o.number, o.title, o.state, (o.gone_at IS NOT NULL) AS gone, \
           orec.id AS record, orec.stage \
         FROM ( \
           SELECT 'blocked-by' AS grp, from_item_id AS other, id FROM ticket_relations \
             WHERE to_item_id = $1 AND type = 'blocks' \
           UNION ALL \
           SELECT 'part-of', to_item_id, id FROM ticket_relations \
             WHERE from_item_id = $1 AND type = 'part-of' \
           UNION ALL \
           SELECT 'relates-to', CASE WHEN from_item_id = $1 THEN to_item_id ELSE from_item_id END, id \
             FROM ticket_relations \
             WHERE (from_item_id = $1 OR to_item_id = $1) AND type = 'relates-to' \
           UNION ALL \
           SELECT 'blocks', to_item_id, id FROM ticket_relations \
             WHERE from_item_id = $1 AND type = 'blocks' \
         ) e \
         JOIN mirror_items o ON o.id = e.other \
         LEFT JOIN records orec ON orec.workspace_id = o.workspace_id AND orec.source_repo = o.repo \
           AND orec.source_number = o.number \
         ORDER BY o.number",
    )
    .bind(item_id)
    .fetch_all(&mut *db)
    .await?;
    let mut groups = RelationGroups::default();
    for row in rows {
        let open = row.state == "open" && !row.gone;
        let item = RelatedItem {
            item_id: row.id,
            number: i64::from(row.number),
            title: row.title,
            stage: stage_word(open, row.stage.as_deref()),
            open,
            record_id: row.record,
        };
        match row.grp.as_str() {
            "part-of" => groups.part_of.push(item),
            "blocked-by" => groups.blocked_by.push(item),
            "blocks" => groups.blocks.push(item),
            _ => groups.relates_to.push(item),
        }
    }
    let tickets: Vec<PartTicket> = parts_of(db, record_id)
        .await?
        .into_iter()
        .map(|part| PartTicket {
            item_id: part.item_id,
            number: part.number,
            title: part.title,
            stage: stage_word(part.open, part.stage.as_deref()),
            open: part.open,
            record_id: part.record_id,
            finished: part.finished,
        })
        .collect();
    let done = i64::try_from(tickets.iter().filter(|ticket| ticket.finished).count()).unwrap_or(0);
    let total = i64::try_from(tickets.len()).unwrap_or(0);
    Ok(Some(TicketRelations {
        item_id,
        groups,
        parts: TicketParts {
            done,
            total,
            tickets,
        },
    }))
}

fn escape_like(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Open issues of the ticket's Product to relate it to: an exact number first, then by prefix, then newest.
pub async fn search_tickets(
    db: &mut PgConnection,
    workspace: i64,
    record_id: i64,
    query: &str,
) -> sqlx::Result<Vec<Candidate>> {
    let Some(item_id) = item_of_record(&mut *db, workspace, record_id).await? else {
        return Ok(Vec::new());
    };
    let trimmed = js_trim(query);
    let text = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let escaped = escape_like(text);
    sqlx::query_as(
        "SELECT o.id AS item_id, o.number::bigint AS number, o.title FROM mirror_items m \
         JOIN mirror_items o ON o.product_id = m.product_id AND o.workspace_id = m.workspace_id \
         WHERE m.id = $1 AND o.id <> m.id AND o.kind = 'issue' AND o.gone_at IS NULL \
           AND ($2 = '' OR o.number::text LIKE $3 OR o.title ILIKE $4) \
         ORDER BY (o.number::text = $2) DESC, (o.number::text LIKE $3) DESC, o.number DESC LIMIT $5",
    )
    .bind(item_id)
    .bind(text)
    .bind(format!("{escaped}%"))
    .bind(format!("%{escaped}%"))
    .bind(SEARCH_LIMIT)
    .fetch_all(db)
    .await
}
