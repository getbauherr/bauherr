use bauherr_core::relations::RelationRefused;
use bauherr_forge::ForgeError;

use crate::error::ApiError;
use crate::forge_io::limits::Hold;
use crate::relations::RelationError;
use crate::store::StoreError;

const REASON_CHARS: usize = 1000;

/// Why a write did not happen. The refusals carry the sentence for the person.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The Product only observes: nothing is written to the forge.
    #[error("{0}")]
    ProductObserving(String),
    #[error("{0}")]
    TargetNotFound(String),
    #[error("{0}")]
    WrongItemKind(String),
    /// The pull request is no longer at the commit that was verified.
    #[error("{0}")]
    HeadMoved(String),
    /// The forge has not finished the merge: try again later.
    #[error("{0}")]
    MergePending(String),
    /// The forge failed twice on a relation link.
    #[error("{0}")]
    ForgeUnavailable(String),
    #[error(transparent)]
    Relation(#[from] RelationRefused),
    /// The Connection is on hold after a used-up rate limit or an outage: the forge was not called.
    #[error("{}", .0.message)]
    Held(Hold),
    #[error(transparent)]
    Forge(#[from] ForgeError),
    /// The forge client of the Connection could not be built.
    #[error(transparent)]
    Connect(#[from] ApiError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<RelationError> for WriteError {
    fn from(error: RelationError) -> Self {
        match error {
            RelationError::Refused(refused) => Self::Relation(refused),
            RelationError::Db(db) => Self::Db(db),
        }
    }
}

/// The reason a failed write leaves in its event: the sentence, cut to 1000 characters.
pub(super) fn error_text(error: &WriteError) -> String {
    error.to_string().chars().take(REASON_CHARS).collect()
}

pub(super) fn assert_active(state: &str, name: &str) -> Result<(), WriteError> {
    if state == "active" {
        Ok(())
    } else {
        Err(WriteError::ProductObserving(format!(
            "Product {name} is observing: nothing is written to the forge."
        )))
    }
}
