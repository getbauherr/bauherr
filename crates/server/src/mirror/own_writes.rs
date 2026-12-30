//! The factory's own forge writes, copied into the Mirror at once.

use async_trait::async_trait;
use bauherr_forge::{Comment, Issue, PullRequest};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::map::{ItemRow, comment_row, item_from_issue, item_from_pull};
use super::store::{ItemContext, upsert_comments, upsert_item};
use crate::forge_io::writer::{MirrorStore, Place};

/// The `MirrorStore` of the forge writer: the same rows a sync would store.
#[derive(Clone)]
pub struct OwnWrites(PgPool);

impl OwnWrites {
    pub const fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    async fn upsert(&self, place: &Place, row: &ItemRow, now: DateTime<Utc>) -> sqlx::Result<()> {
        let mut context = ItemContext {
            workspace: place.workspace,
            product: place.product,
            source: place.source,
            repo: place.repo.clone(),
            now,
            touched: Vec::new(),
        };
        upsert_item(&self.0, &mut context, row).await.map(drop)
    }
}

#[async_trait]
impl MirrorStore for OwnWrites {
    async fn upsert_issue(
        &self,
        place: &Place,
        issue: &Issue,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()> {
        self.upsert(place, &item_from_issue(issue), now).await
    }

    async fn upsert_pull(
        &self,
        place: &Place,
        pull: &PullRequest,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()> {
        self.upsert(place, &item_from_pull(pull), now).await
    }

    async fn upsert_comment(
        &self,
        workspace: i64,
        item: i64,
        comment: &Comment,
    ) -> sqlx::Result<()> {
        let mut conn = self.0.acquire().await?;
        upsert_comments(&mut conn, workspace, item, &[comment_row(comment)]).await
    }
}
