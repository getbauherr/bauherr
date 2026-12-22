use bauherr_core::intake::{
    FactsComment, FactsInput, FactsSimilar, IntakeFacts, SIMILAR_LIMIT, intake_facts,
};
use bauherr_core::text::disclosure::DISCLOSURE;
use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection};

use crate::mirror::search::similar_items;
use crate::store::records::StoredRecord;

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
pub async fn load_intake_facts(
    conn: &mut PgConnection,
    stored: &StoredRecord,
) -> sqlx::Result<IntakeFacts> {
    let source = &stored.record.source;
    let item: Option<IssueBody> = sqlx::query_as(
        "SELECT id, body FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'issue'",
    )
    .bind(stored.workspace)
    .bind(&source.repo)
    .bind(i32::try_from(source.number).unwrap_or(i32::MAX))
    .fetch_optional(&mut *conn)
    .await?;
    let (comments, similar) = match &item {
        Some(item) => {
            let rows: Vec<CommentRow> = sqlx::query_as(
                "SELECT author, body, coalesce(forge_created_at, 'epoch') AS at FROM mirror_comments WHERE item_id = $1",
            )
            .bind(item.id)
            .fetch_all(&mut *conn)
            .await?;
            let hits = similar_items(
                conn,
                item.id,
                i64::try_from(SIMILAR_LIMIT).unwrap_or(5),
                None,
            )
            .await?;
            let comments = rows
                .into_iter()
                .map(|row| FactsComment {
                    author: row.author.unwrap_or_default(),
                    body: row.body.unwrap_or_default(),
                    created_at: row.at,
                })
                .collect::<Vec<_>>();
            let similar = hits
                .into_iter()
                .map(|hit| FactsSimilar {
                    number: hit.number,
                    title: hit.title,
                    state: hit.state.as_str().to_owned(),
                })
                .collect();
            (comments, similar)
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
