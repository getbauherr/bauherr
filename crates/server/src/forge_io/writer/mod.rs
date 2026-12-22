//! Every write to a forge. A write is refused while the Product only observes or its Connection is on hold,
//! leaves `forge.write.*` events on the record it is made for, and is copied into the Mirror afterwards.

mod branch;
mod error;
mod merge;
mod product;
mod record;
mod relation;
mod session;
mod stack;
mod store;

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_forge::{Comment, Issue, PullRequest};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

pub use self::branch::BranchUpdate;
pub use self::error::WriteError;
pub use self::merge::is_fixable_refusal;
pub use self::product::NewIssue;
pub use self::stack::{StackBase, stack_base_of, stacked_on_record};
pub use self::store::{ProductTarget, Target};
use crate::clock::Clock;
use crate::state::Forges;

pub type Result<T, E = WriteError> = std::result::Result<T, E>;

/// Where a mirrored item belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub workspace: i64,
    pub product: i64,
    pub source: i64,
    pub repo: String,
}

/// The Mirror rows a write leaves behind, so the factory sees its own change before the next sync.
#[async_trait]
pub trait MirrorStore: Send + Sync {
    async fn upsert_issue(
        &self,
        place: &Place,
        issue: &Issue,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()>;
    async fn upsert_pull(
        &self,
        place: &Place,
        pull: &PullRequest,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()>;
    /// `item` is the mirrored issue or pull request the comment is on.
    async fn upsert_comment(
        &self,
        workspace: i64,
        item: i64,
        comment: &Comment,
    ) -> sqlx::Result<()>;
}

/// The only way to change a forge. Cheap to clone.
#[derive(Clone)]
pub struct ForgeWriter {
    pool: PgPool,
    forges: Arc<dyn Forges>,
    clock: Arc<dyn Clock>,
    mirror: Arc<dyn MirrorStore>,
}

pub(crate) fn writer_for(
    pool: PgPool,
    forges: Arc<dyn Forges>,
    clock: Arc<dyn Clock>,
    mirror: Arc<dyn MirrorStore>,
) -> ForgeWriter {
    ForgeWriter {
        pool,
        forges,
        clock,
        mirror,
    }
}

/// The writer for tests outside the crate. The server builds its own, inside the crate.
#[cfg(feature = "fake-forge")]
pub fn test_writer(state: &crate::state::AppState, mirror: Arc<dyn MirrorStore>) -> ForgeWriter {
    writer_for(
        state.pool.clone(),
        state.forges.clone(),
        state.clock.clone(),
        mirror,
    )
}
