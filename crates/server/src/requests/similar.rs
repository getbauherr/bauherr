use bauherr_core::requests::{Similar, SimilarItem, similar_open as best_match};
use sqlx::PgExecutor;

/// The open issue of the Product that the text asks for again, if one comes close enough.
pub async fn similar_open(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
    text: &str,
) -> sqlx::Result<Option<Similar>> {
    let rows: Vec<(i32, String, Option<String>)> = sqlx::query_as(
        "SELECT number, title, url FROM mirror_items
         WHERE workspace_id = $1 AND product_id = $2 AND kind = 'issue' AND state = 'open'
           AND gone_at IS NULL
         ORDER BY id",
    )
    .bind(workspace)
    .bind(product)
    .fetch_all(db)
    .await?;
    let open: Vec<SimilarItem> = rows
        .into_iter()
        .map(|(number, title, url)| SimilarItem {
            number: i64::from(number),
            title,
            url,
        })
        .collect();
    Ok(best_match(text, &open))
}
