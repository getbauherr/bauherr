//! The Retro: an owner-led look back at a range of time, a conversation with the model that proposes
//! changes to the Memory documents and new tickets, and the outcome the owner applies.
//!
//! The Memory documents' own page and save action are in `memory`; their versions are in
//! `store::memory`.

pub mod actions;
pub mod apply;
pub mod converse;
pub mod error;
pub mod history;
pub mod memory;
pub mod opening;
pub mod outcome;
pub mod range;
pub mod store;
pub mod views;

use bauherr_core::decisions::Person;
use bauherr_core::retro::outcome::guard as holds_retro;

pub use error::{Error, MemoryError};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Who acts, and in which Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub person: Person,
    pub workspace: i64,
}

impl Who {
    /// Only a Bauherr of the Workspace holds a Retro.
    pub(crate) fn guard(&self) -> Result<()> {
        Ok(holds_retro(&self.person, self.workspace)?)
    }
}
