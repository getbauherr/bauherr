//! Read functions of server areas that are still empty (mirror, intake, readiness, requests, relations, steer),
//! ported under their TypeScript names so the ticket views can call them. The owning slice replaces each one.

use bauherr_core::fold::fold;
use bauherr_core::intake::{FactsComment, FactsInput, FactsSimilar, IntakeFacts, intake_facts};
use bauherr_core::readiness::{NOT_STARTED_AFTER_MS, RECENT_PULLS};
use bauherr_core::requests::{CommentFileRow, CommentFileView};
use bauherr_core::state::FoldOptions;
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_core::views::iso::iso;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};
use ts_rs::TS;

use crate::store::Result;
use crate::store::events::read_events;
use crate::store::records::StoredRecord;

const MIN_WORD_LENGTH: usize = 4;

/// Declares a stored word list as an enum read from a text column.
macro_rules! stored_words {
    ($name:ident { $($variant:ident = $word:literal),+ }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
        #[serde(rename_all = "lowercase")]
        #[ts(export)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = sqlx::Error;

            fn try_from(text: String) -> sqlx::Result<Self> {
                match text.as_str() {
                    $($word => Ok(Self::$variant),)+
                    _ => Err(sqlx::Error::Decode(format!("unknown word {text:?}").into())),
                }
            }
        }
    };
}

stored_words!(ItemKind { Issue = "issue", Pr = "pr" });
stored_words!(ItemState { Open = "open", Closed = "closed", Merged = "merged" });

/// A mirrored issue or pull request that matches a search.
#[derive(Debug, Clone, PartialEq, Serialize, FromRow, TS)]
#[ts(export)]
pub struct ItemHit {
    pub(crate) id: i64,
    pub(crate) repo: String,
    pub(crate) number: i32,
    #[sqlx(try_from = "String")]
    pub(crate) kind: ItemKind,
    pub(crate) title: String,
    #[sqlx(try_from = "String")]
    pub(crate) state: ItemState,
    pub(crate) url: String,
    pub(crate) rank: f32,
}

#[derive(FromRow)]
struct OwnItem {
    title: String,
    product_id: i64,
    workspace_id: i64,
}

fn query_words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in text
        .to_lowercase()
        .split(|c: char| !(c.is_alphabetic() || c.is_numeric()))
    {
        if word.chars().count() >= MIN_WORD_LENGTH && !words.iter().any(|known| known == word) {
            words.push(word.to_owned());
        }
    }
    words
}

macro_rules! vector {
    () => {
        "to_tsvector('simple', coalesce(i.title, '') || ' ' || coalesce(i.body, ''))"
    };
}

macro_rules! content_words {
    () => {
        "(SELECT q.word FROM jsonb_array_elements_text($7::jsonb) AS q(word) \
          WHERE numnode(plainto_tsquery('english', q.word)) > 0 \
            AND numnode(plainto_tsquery('german', q.word)) > 0)"
    };
}

macro_rules! shared_words {
    () => {
        concat!(
            "(SELECT count(*) FROM ",
            content_words!(),
            " AS c(word) WHERE ",
            vector!(),
            " @@ plainto_tsquery('simple', c.word))"
        )
    };
}

/// Items of the same Product that share enough words with the title of the item, best match first.
pub(crate) async fn similar_items(
    db: &mut PgConnection,
    item_id: i64,
    limit: i64,
    kind: Option<ItemKind>,
) -> sqlx::Result<Vec<ItemHit>> {
    let own: Option<OwnItem> =
        sqlx::query_as("SELECT title, product_id, workspace_id FROM mirror_items WHERE id = $1")
            .bind(item_id)
            .fetch_optional(&mut *db)
            .await?;
    let Some(own) = own else {
        return Ok(Vec::new());
    };
    let words = query_words(&own.title);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let hits = sqlx::query_as(concat!(
        "SELECT i.id, i.repo, i.number, i.kind, i.title, i.state, coalesce(i.url, '') AS url, \
           ts_rank(",
        vector!(),
        ", websearch_to_tsquery('simple', $6)) AS rank \
         FROM mirror_items i \
         WHERE i.gone_at IS NULL AND i.workspace_id = $1 AND i.product_id = $2 AND i.id <> $3 \
           AND ($4::text IS NULL OR i.kind = $4) \
           AND ",
        vector!(),
        " @@ websearch_to_tsquery('simple', $6) \
           AND least(2, (SELECT count(*) FROM ",
        content_words!(),
        " AS r(word))) >= 1 \
           AND ",
        shared_words!(),
        " >= least(2, (SELECT count(*) FROM ",
        content_words!(),
        " AS r(word))) \
         ORDER BY ",
        shared_words!(),
        " DESC, rank DESC, i.forge_updated_at DESC NULLS LAST, i.id DESC LIMIT $5"
    ))
    .bind(own.workspace_id)
    .bind(own.product_id)
    .bind(item_id)
    .bind(kind.map(ItemKind::as_str))
    .bind(limit)
    .bind(words.join(" or "))
    .bind(Value::from(words))
    .fetch_all(db)
    .await?;
    Ok(hits)
}

#[derive(FromRow)]
struct IssueBody {
    id: i64,
    body: Option<String>,
}

#[derive(FromRow)]
struct CommentRow {
    author: Option<String>,
    body: Option<String>,
    at: DateTime<Utc>,
}

/// What intake knows about the ticket: missing fields, similar issues, the rounds of questions.
pub(crate) async fn load_intake_facts(
    db: &mut PgConnection,
    stored: &StoredRecord,
) -> sqlx::Result<IntakeFacts> {
    let source = &stored.record.source;
    let item: Option<IssueBody> = sqlx::query_as(
        "SELECT id, body FROM mirror_items \
         WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'issue'",
    )
    .bind(stored.workspace)
    .bind(&source.repo)
    .bind(i32::try_from(source.number).unwrap_or(i32::MAX))
    .fetch_optional(&mut *db)
    .await?;
    let (comments, similar) = match &item {
        Some(item) => {
            let rows: Vec<CommentRow> = sqlx::query_as(
                "SELECT author, body, coalesce(forge_created_at, 'epoch') AS at \
                 FROM mirror_comments WHERE item_id = $1",
            )
            .bind(item.id)
            .fetch_all(&mut *db)
            .await?;
            let hits = similar_items(db, item.id, 5, None).await?;
            (
                rows.into_iter()
                    .map(|row| FactsComment {
                        author: row.author.unwrap_or_default(),
                        body: row.body.unwrap_or_default(),
                        created_at: row.at,
                    })
                    .collect::<Vec<_>>(),
                hits.into_iter()
                    .map(|hit| FactsSimilar {
                        number: i64::from(hit.number),
                        title: hit.title,
                        state: hit.state.as_str().to_owned(),
                    })
                    .collect(),
            )
        }
        None => (Vec::new(), Vec::new()),
    };
    Ok(intake_facts(FactsInput {
        kind: stored.record.kind,
        body: item
            .as_ref()
            .and_then(|item| item.body.as_deref())
            .unwrap_or(""),
        reporter: &source.reporter,
        comments: &comments,
        similar,
        disclosure: DISCLOSURE,
    }))
}

/// Why a pull request that was built got no checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum NotStartedCause {
    Conflict,
    CiDown,
    NoWorkflow,
}

/// A ticket whose pull request has waited for its checks for over an hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NotStarted {
    pub(crate) record_id: i64,
    pub(crate) number: i64,
    pub(crate) product: i64,
    pub(crate) since: String,
    pub(crate) waited_minutes: i64,
    pub(crate) cause: NotStartedCause,
    pub(crate) text: String,
}

#[derive(FromRow)]
struct WaitingRow {
    id: i64,
    number: i32,
    product_id: i64,
    since: DateTime<Utc>,
    conflicts: bool,
    base_ref: Option<String>,
}

fn cause_of(conflicts: bool, recent: &[Vec<String>]) -> NotStartedCause {
    if conflicts {
        NotStartedCause::Conflict
    } else if !recent.is_empty() && recent.iter().all(Vec::is_empty) {
        NotStartedCause::CiDown
    } else {
        NotStartedCause::NoWorkflow
    }
}

fn cause_text(cause: NotStartedCause, base: Option<&str>) -> String {
    match cause {
        NotStartedCause::Conflict => format!(
            "The pull request conflicts with {}: a conflicting pull request gets no CI.",
            base.unwrap_or("its base")
        ),
        NotStartedCause::CiDown => format!(
            "No workflow ran on the last {RECENT_PULLS} pull requests either: CI is down or missing."
        ),
        NotStartedCause::NoWorkflow => "No workflow matched this change.".to_owned(),
    }
}

async fn recent_pulls(db: &mut PgConnection, product: i64) -> sqlx::Result<Vec<Vec<String>>> {
    let rows: Vec<(Json<Vec<String>>,)> = sqlx::query_as(
        "SELECT coalesce((SELECT jsonb_agg(DISTINCT c.name) FROM mirror_checks c WHERE c.item_id = p.id), \
           '[]'::jsonb) AS checks \
         FROM (SELECT i.id FROM mirror_items i \
           WHERE i.product_id = $1 AND i.kind = 'pr' AND i.gone_at IS NULL \
           ORDER BY i.forge_created_at DESC NULLS LAST, i.id DESC LIMIT $2) p",
    )
    .bind(product)
    .bind(i64::try_from(RECENT_PULLS).unwrap_or(10))
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(Json(checks),)| checks).collect())
}

/// The tickets in verify whose pull request got no checks for an hour, oldest first.
pub(crate) async fn load_not_started(
    db: &mut PgConnection,
    workspace: i64,
    now: DateTime<Utc>,
    product: Option<i64>,
    record: Option<i64>,
) -> sqlx::Result<Vec<NotStarted>> {
    let rows: Vec<WaitingRow> = sqlx::query_as(
        "SELECT r.id, r.source_number AS number, r.product_id, pe.created_at AS since, \
           (i.conflict_sha IS NOT NULL AND i.conflict_sha = i.head_sha) AS conflicts, i.base_ref \
         FROM records r \
         JOIN products p ON p.id = r.product_id AND btrim(coalesce(p.required_checks, '')) <> '' \
         JOIN LATERAL ( \
           SELECT e.created_at, e.data->>'patchId' AS patch_id, e.data->>'headSha' AS head_sha, \
             (e.data->>'pr')::integer AS pr \
           FROM events e WHERE e.record_id = r.id AND e.type IN ('build.submitted', 'pull.adopted') \
           ORDER BY e.id DESC LIMIT 1) pe ON true \
         JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
           AND i.number = pe.pr AND i.kind = 'pr' AND i.state = 'open' AND i.head_sha = pe.head_sha \
         WHERE r.workspace_id = $1 AND r.stage = 'verify' AND r.waiting_on <> 'nobody' \
           AND r.parked IS NULL AND pe.created_at <= $2 \
           AND ($3::bigint IS NULL OR r.product_id = $3) AND ($4::bigint IS NULL OR r.id = $4) \
           AND NOT EXISTS (SELECT 1 FROM mirror_checks c WHERE c.item_id = i.id AND c.sha = pe.head_sha) \
           AND NOT EXISTS (SELECT 1 FROM events d WHERE d.record_id = r.id AND d.type = 'checks.finished' \
             AND d.data->>'patchId' = pe.patch_id) \
         ORDER BY pe.created_at, r.id",
    )
    .bind(workspace)
    .bind(now - TimeDelta::milliseconds(NOT_STARTED_AFTER_MS))
    .bind(product)
    .bind(record)
    .fetch_all(&mut *db)
    .await?;
    let mut pulls: Vec<(i64, Vec<Vec<String>>)> = Vec::new();
    let mut found = Vec::new();
    for row in rows {
        if !pulls.iter().any(|(id, _)| *id == row.product_id) {
            let recent = recent_pulls(db, row.product_id).await?;
            pulls.push((row.product_id, recent));
        }
        let recent = pulls
            .iter()
            .find(|(id, _)| *id == row.product_id)
            .map_or(&[][..], |(_, recent)| recent.as_slice());
        let cause = cause_of(row.conflicts, recent);
        found.push(NotStarted {
            record_id: row.id,
            number: i64::from(row.number),
            product: row.product_id,
            since: iso(&row.since),
            waited_minutes: (now - row.since).num_milliseconds().div_euclid(60_000),
            cause,
            text: cause_text(cause, row.base_ref.as_deref()),
        });
    }
    Ok(found)
}

/// The Product of a record.
pub(crate) async fn product_of_record(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT product_id FROM records WHERE id = $1")
        .bind(record_id)
        .fetch_optional(db)
        .await
}

/// The conversation the owner steers the ticket in.
pub(crate) async fn find_steer_conversation(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM conversations WHERE record_id = $1 AND workspace_id = $2 AND title = $3 \
         ORDER BY id LIMIT 1",
    )
    .bind(record_id)
    .bind(workspace)
    .bind(format!("Ticket {record_id} steering"))
    .fetch_optional(db)
    .await
}

/// The conversation of the comments on the request.
pub(crate) async fn find_request_conversation(
    db: impl PgExecutor<'_>,
    workspace: i64,
    record_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM conversations WHERE record_id = $1 AND workspace_id = $2 AND title = $3 \
         ORDER BY id LIMIT 1",
    )
    .bind(record_id)
    .bind(workspace)
    .bind(bauherr_core::requests::comments_title(record_id))
    .fetch_optional(db)
    .await
}

#[derive(FromRow)]
struct FileRow {
    id: i64,
    message_id: i64,
    conversation_id: i64,
    name: String,
    content_type: String,
}

/// The sent files of the comments of a record, with the message each belongs to.
pub(crate) async fn comment_file_rows(
    db: impl PgExecutor<'_>,
    record_id: i64,
) -> sqlx::Result<Vec<CommentFileRow>> {
    let rows: Vec<FileRow> = sqlx::query_as(
        "SELECT f.id, f.message_id, f.conversation_id, f.name, f.content_type \
         FROM conversation_files f JOIN conversations c ON c.id = f.conversation_id \
         WHERE c.record_id = $1 AND f.message_id IS NOT NULL ORDER BY f.id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| CommentFileRow {
            message_id: row.message_id,
            file: CommentFileView {
                id: row.id,
                conversation_id: row.conversation_id,
                name: row.name,
                content_type: row.content_type,
            },
        })
        .collect())
}

/// A part of an epic: a child issue with its record, finished when its ticket is done or closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub(crate) item_id: i64,
    pub(crate) number: i64,
    pub(crate) title: String,
    pub(crate) open: bool,
    pub(crate) stage: Option<String>,
    pub(crate) record_id: Option<i64>,
    pub(crate) finished: bool,
}

#[derive(FromRow)]
struct PartRow {
    id: i64,
    number: i32,
    title: String,
    open: bool,
    record: Option<i64>,
    stage: Option<String>,
}

/// The parts of the epic the record is, by number.
pub(crate) async fn parts_of(db: &mut PgConnection, record_id: i64) -> Result<Vec<Part>> {
    let rows: Vec<PartRow> = sqlx::query_as(
        "SELECT c.id, c.number, c.title, (c.state = 'open') AS open, rec.id AS record, rec.stage \
         FROM records mine \
         JOIN mirror_items me ON me.workspace_id = mine.workspace_id AND me.repo = mine.source_repo \
           AND me.number = mine.source_number AND me.kind = 'issue' \
         JOIN ticket_relations r ON r.to_item_id = me.id AND r.type = 'part-of' \
         JOIN mirror_items c ON c.id = r.from_item_id AND c.gone_at IS NULL \
         LEFT JOIN records rec ON rec.workspace_id = c.workspace_id AND rec.source_repo = c.repo \
           AND rec.source_number = c.number \
         WHERE mine.id = $1 ORDER BY c.number",
    )
    .bind(record_id)
    .fetch_all(&mut *db)
    .await?;
    let mut parts = Vec::with_capacity(rows.len());
    for row in rows {
        let finished = match row.record {
            None => !row.open,
            Some(record) => {
                let events = read_events(&mut *db, record).await?;
                let state = fold(
                    events.iter().map(|stored| &stored.event),
                    FoldOptions::default(),
                );
                state.stage == bauherr_core::events::Stage::Done || state.closed.is_some()
            }
        };
        parts.push(Part {
            item_id: row.id,
            number: i64::from(row.number),
            title: row.title,
            open: row.open,
            stage: row.stage,
            record_id: row.record,
            finished,
        });
    }
    Ok(parts)
}
