use bauherr_core::intake::Action;
use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use super::candidates::classify_where;

/// An open issue intake holds back, with the reason, as the board lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldItem {
    pub item_id: i64,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub reason: &'static str,
}

/// The issues of the Product that wait for the label or for tomorrow's budget.
pub async fn held_items(
    conn: &mut PgConnection,
    product: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<HeldItem>> {
    Ok(classify_where(conn, None, Some(product), now)
        .await?
        .into_iter()
        .filter(|classified| classified.is(Action::Hold))
        .map(|classified| HeldItem {
            item_id: classified.item_id,
            repo: classified.candidate.repo,
            number: classified.candidate.number,
            title: classified.title,
            url: classified.url,
            author: classified.candidate.item.author,
            reason: classified.selection.reason,
        })
        .collect())
}
