//! Typed edges between mirrored issues: the store, the rules checked against it, the two-way sync with the
//! forge, and what the edges say about blockers and parts.

pub mod blockers;
pub(crate) mod forge_link;
pub mod keep;
pub mod parts;
pub mod proposal;
pub mod relate;
pub mod store;
pub mod sync;

use bauherr_core::relations::RelationRefused;

/// A relation the rules refuse, with the sentence for the person, or the database error behind the check.
#[derive(Debug, thiserror::Error)]
pub enum RelationError {
    #[error(transparent)]
    Refused(#[from] RelationRefused),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}
