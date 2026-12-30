//! The Mirror: a copy of the forge's issues, pull requests, comments and checks, kept fresh by polling and by
//! webhooks, and the reactions that turn what it sees into lifecycle events.

pub mod facts;
pub mod hooks;
pub mod live;
pub mod map;
pub mod own_writes;
pub mod pulls;
pub mod react;
pub mod react_run;
pub mod react_store;
pub mod search;
pub mod sources;
pub mod store;
pub mod sync;

use async_trait::async_trait;
use bauherr_forge::{ForgeError, Issue};
use sqlx::PgConnection;

use crate::error::ApiError;
use crate::store::StoreError;
use sources::SourceRow;
use store::ItemContext;

pub use live::LiveNeighbours;
pub use own_writes::OwnWrites;
pub use react_run::{Engine, react_to_items, react_to_open_records, react_to_records};
pub use search::{ItemFilter, ItemHit, search_items, similar_items};
pub use sync::{Sync, SyncResult, refresh_item, sync_sources};

pub type BoxError = Box<dyn std::error::Error + Send + std::marker::Sync>;

#[derive(Debug, thiserror::Error)]
pub enum MirrorError {
    #[error(transparent)]
    Forge(#[from] ForgeError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    /// No forge client for the Connection.
    #[error(transparent)]
    Reader(#[from] ApiError),
    #[error(transparent)]
    Secret(#[from] crate::secrets::SecretError),
    /// An error of the engine or of another slice behind [`Neighbours`].
    #[error(transparent)]
    Outside(BoxError),
}

impl MirrorError {
    /// The forge error behind this one, also when another slice passed it on.
    pub fn forge(&self) -> Option<&ForgeError> {
        match self {
            Self::Forge(error) => Some(error),
            Self::Outside(error) => error
                .downcast_ref()
                .or_else(|| error.downcast_ref::<Self>().and_then(Self::forge)),
            _ => None,
        }
    }
}

impl From<MirrorError> for ApiError {
    fn from(error: MirrorError) -> Self {
        Self::Internal(Box::new(error))
    }
}

/// What the sync asks of the slices next to it.
#[async_trait]
pub trait Neighbours: Send + std::marker::Sync {
    /// Relations: brings the stored edges of issue `item` in line with the parent and the blockers the forge
    /// reports (`core/relations/sync.ts`).
    async fn sync_relations(
        &self,
        conn: &mut PgConnection,
        context: &ItemContext,
        item: i64,
        issue: &Issue,
    ) -> Result<(), BoxError>;

    /// Readiness: stores the risk areas the file paths of the repository suggest; `None` (no listing) forgets
    /// them (`suggestRiskAreas` and `saveSuggestions` of `core/readiness/suggest.ts`).
    async fn save_risk_suggestions(
        &self,
        conn: &mut PgConnection,
        source: i64,
        paths: Option<&[String]>,
    ) -> Result<(), BoxError>;

    /// Runs after a poll or a single refresh stored `items` of `source`: intake enters new issues, then the
    /// Tickets of the items react (`afterSync` of `jobs/intake.ts`).
    async fn after_stored(&self, source: &SourceRow, items: &[i64]) -> Result<(), BoxError>;
}
