//! The forge issue a run works on, as reference data: its text, its newest comments, the adopted pull request.

use bauherr_core::intake::ItemKind;
use bauherr_core::limits::{is_js_space, utf16_len, utf16_prefix};
use bauherr_core::text::disclosure::DISCLOSURE;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection};

use crate::api::iso;
use crate::store::records::StoredRecord;

pub const BODY_LIMIT: usize = 8000;
pub const COMMENT_LIMIT: usize = 2000;
pub const COMMENTS_LIMIT: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceText {
    pub number: i64,
    pub title: String,
    pub author: Option<String>,
    pub body: String,
    pub body_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceComment {
    pub author: Option<String>,
    pub at: Option<String>,
    /// Written by the factory itself: it starts with the disclosure line.
    pub factory: bool,
    pub body: String,
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackSource {
    pub issue: SourceText,
    /// The newest `COMMENTS_LIMIT` comments, oldest first.
    pub comments: Vec<SourceComment>,
    pub older_comments_left_out: i64,
    pub pull: Option<SourceText>,
}

#[derive(FromRow)]
struct Item {
    id: i64,
    number: i64,
    title: String,
    author: Option<String>,
    body: Option<String>,
}

#[derive(FromRow)]
struct Comment {
    author: Option<String>,
    body: Option<String>,
    at: Option<DateTime<Utc>>,
}

fn cut(text: Option<String>, limit: usize) -> (String, bool) {
    let text = text.unwrap_or_default();
    (
        utf16_prefix(&text, limit).to_owned(),
        utf16_len(&text) > limit,
    )
}

fn text_of(item: Item) -> SourceText {
    let (body, body_cut) = cut(item.body, BODY_LIMIT);
    SourceText {
        number: item.number,
        title: item.title,
        author: item.author,
        body,
        body_cut,
    }
}

async fn item(
    conn: &mut PgConnection,
    stored: &StoredRecord,
    kind: ItemKind,
    number: i64,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(
        "SELECT id, number::bigint AS number, title, author, body FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND kind = $3 AND number = $4",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .bind(kind.as_str())
    .bind(number)
    .fetch_optional(conn)
    .await
}

/// The mirrored issue of the record; `None` while the Mirror does not have it.
pub(super) async fn load(
    conn: &mut PgConnection,
    stored: &StoredRecord,
) -> sqlx::Result<Option<PackSource>> {
    let source = &stored.record.source;
    let Some(issue) = item(conn, stored, ItemKind::Issue, source.number).await? else {
        return Ok(None);
    };
    let pull = match &source.adopted {
        Some(adopted) => item(conn, stored, ItemKind::Pr, adopted.pr).await?,
        None => None,
    };
    let latest: Vec<Comment> = sqlx::query_as(
        "SELECT author, body, forge_created_at AS at FROM (
           SELECT id, author, body, forge_created_at FROM mirror_comments WHERE item_id = $1
           ORDER BY forge_created_at DESC NULLS LAST, id DESC LIMIT $2
         ) latest ORDER BY forge_created_at ASC NULLS FIRST, id ASC",
    )
    .bind(issue.id)
    .bind(COMMENTS_LIMIT)
    .fetch_all(&mut *conn)
    .await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM mirror_comments WHERE item_id = $1")
        .bind(issue.id)
        .fetch_one(conn)
        .await?;
    let shown = i64::try_from(latest.len()).unwrap_or(COMMENTS_LIMIT);
    let comments = latest
        .into_iter()
        .map(|comment| {
            let factory = comment
                .body
                .as_deref()
                .is_some_and(|body| body.trim_start_matches(is_js_space).starts_with(DISCLOSURE));
            let (body, cut) = cut(comment.body, COMMENT_LIMIT);
            SourceComment {
                author: comment.author,
                at: comment.at.map(iso),
                factory,
                body,
                cut,
            }
        })
        .collect();
    Ok(Some(PackSource {
        issue: text_of(issue),
        comments,
        older_comments_left_out: total - shown,
        pull: pull.map(text_of),
    }))
}
