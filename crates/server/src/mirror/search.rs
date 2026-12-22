//! Full-text search over the Mirror, and the items that resemble one item.

use std::sync::LazyLock;

use bauherr_core::intake::{ItemKind, ItemState};
use fancy_regex::Regex;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor, Row};

use crate::store::word_of;

/// A word of a title counts for similarity from this many characters.
pub const MIN_WORD_LENGTH: usize = 4;
/// Two items are similar when they share this many content words, or the only one a title has.
pub const MIN_SHARED_WORDS: i32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFilter<'a> {
    pub workspace: i64,
    pub product: Option<i64>,
    /// Read like a web search: quotes, `-word`, `or`.
    pub query: &'a str,
    pub kind: Option<ItemKind>,
    pub state: Option<ItemState>,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemHit {
    pub id: i64,
    pub repo: String,
    pub number: i64,
    pub kind: ItemKind,
    pub title: String,
    pub state: ItemState,
    /// Empty when the forge gave none.
    pub url: String,
    pub rank: f64,
}

impl FromRow<'_, PgRow> for ItemHit {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        let rank: f32 = row.try_get("rank")?;
        Ok(Self {
            id: row.try_get("id")?,
            repo: row.try_get("repo")?,
            number: row.try_get("number")?,
            kind: word_of(row, "kind", ItemKind::from_word)?,
            title: row.try_get("title")?,
            state: word_of(row, "state", ItemState::from_word)?,
            url: row.try_get::<Option<String>, _>("url")?.unwrap_or_default(),
            rank: rank.to_string().parse().unwrap_or_else(|_| f64::from(rank)),
        })
    }
}

/// The items of the Workspace that match the query, best match first; items that are gone are left out.
pub async fn search_items(
    db: impl PgExecutor<'_>,
    filter: &ItemFilter<'_>,
) -> Result<Vec<ItemHit>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.id, i.repo, i.number::bigint AS number, i.kind, i.title, i.state, i.url,
           ts_rank(to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, '')),
             websearch_to_tsquery('simple', $2)) AS rank
         FROM mirror_items i
         WHERE i.gone_at IS NULL AND i.workspace_id = $1
           AND ($3::bigint IS NULL OR i.product_id = $3)
           AND ($4::text IS NULL OR i.kind = $4)
           AND ($5::text IS NULL OR i.state = $5)
           AND to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, ''))
             @@ websearch_to_tsquery('simple', $2)
         ORDER BY rank DESC, i.forge_updated_at DESC NULLS LAST, i.id
         LIMIT $6",
    )
    .bind(filter.workspace)
    .bind(filter.query)
    .bind(filter.product)
    .bind(filter.kind.map(ItemKind::as_str))
    .bind(filter.state.map(ItemState::as_str))
    .bind(filter.limit)
    .fetch_all(db)
    .await
}

static WORD: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").ok());

/// The words of a text that count for similarity: lower case, letters and digits, each once, in order.
pub fn query_words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut words: Vec<String> = Vec::new();
    let Some(word) = WORD.as_ref() else {
        return words;
    };
    for found in word.find_iter(&lower).flatten() {
        let found = found.as_str();
        if found.chars().count() >= MIN_WORD_LENGTH && !words.iter().any(|known| known == found) {
            words.push(found.to_owned());
        }
    }
    words
}

#[derive(FromRow)]
struct OwnRow {
    title: String,
    product_id: i64,
    workspace_id: i64,
}

/// Other items of the same Product whose title or body shares enough content words with the title of
/// `item_id`: words that neither the English nor the German dictionary drops. More shared words first.
pub async fn similar_items(
    conn: &mut PgConnection,
    item_id: i64,
    limit: i64,
    kind: Option<ItemKind>,
) -> Result<Vec<ItemHit>, sqlx::Error> {
    let own: Option<OwnRow> =
        sqlx::query_as("SELECT title, product_id, workspace_id FROM mirror_items WHERE id = $1")
            .bind(item_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(own) = own else {
        return Ok(Vec::new());
    };
    let words = query_words(&own.title);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as(
        "WITH content AS (
           SELECT q.word FROM jsonb_array_elements_text($5::jsonb) AS q(word)
           WHERE numnode(plainto_tsquery('english', q.word)) > 0 AND numnode(plainto_tsquery('german', q.word)) > 0),
         required AS (SELECT least($8::int, (SELECT count(*) FROM content)) AS n),
         scored AS (
           SELECT i.id, i.repo, i.number::bigint AS number, i.kind, i.title, i.state, i.url, i.forge_updated_at,
             ts_rank(to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, '')),
               websearch_to_tsquery('simple', $6)) AS rank,
             (SELECT count(*) FROM content c
              WHERE to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, ''))
                @@ plainto_tsquery('simple', c.word)) AS shared
           FROM mirror_items i
           WHERE i.gone_at IS NULL AND i.workspace_id = $2 AND i.product_id = $3 AND i.id <> $1
             AND ($4::text IS NULL OR i.kind = $4)
             AND to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, ''))
               @@ websearch_to_tsquery('simple', $6))
         SELECT s.id, s.repo, s.number, s.kind, s.title, s.state, s.url, s.rank
         FROM scored s, required
         WHERE required.n >= 1 AND s.shared >= required.n
         ORDER BY s.shared DESC, s.rank DESC, s.forge_updated_at DESC NULLS LAST, s.id DESC
         LIMIT $7",
    )
    .bind(item_id)
    .bind(own.workspace_id)
    .bind(own.product_id)
    .bind(kind.map(ItemKind::as_str))
    .bind(Json(&words))
    .bind(words.join(" or "))
    .bind(limit)
    .bind(MIN_SHARED_WORDS)
    .fetch_all(conn)
    .await
}
