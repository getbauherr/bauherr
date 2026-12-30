//! Releases of a Product: what its forge says is released and deployed, the Tickets merged since, the notes
//! for the people who use the Product, and the run that tags, deploys, checks, publishes and tells the
//! requesters. The pure rules are `bauherr_core::releases`.

pub mod actions;
pub mod live;
pub mod merged;
pub mod notes_store;
pub mod panel;
pub mod ready;
pub mod run;
pub mod run_store;
pub mod state;
mod steps;
pub mod view;

pub use crate::error::ActionResult;
pub use actions::{
    NoteAddRequest, NoteEditRequest, NoteRef, ReleaseAnswerRequest, ReleaseStartRequest,
    ReleasesPageView, add_note, answer_release, edit_note, releases_page_view, remove_note,
    start_release, write_notes,
};
pub use live::{LiveVersion, live_version_of};
pub use merged::{MergedTicket, merged_tickets};
pub use notes_store::{
    NotesAt, StoredNotes, UNRELEASED, add_item, edit_item, read_notes, remove_item, ticket_facts,
    write_notes_for,
};
pub use panel::{ReleasePanel, ReleaseRunView, release_panel, run_view};
pub use ready::{Proposal, ReleaseReady, ready_to_release};
pub use run::{DEPLOY_LIMIT_MINUTES, Releaser, StartInput};
pub use run_store::LEASE_MINUTES;
pub use state::{
    Checks, ReleaseState, ReleaseStates, checks_of, read_release_state, refresh_release_state,
};
pub use view::{PastVersion, ReleasesView, partition, releases_page};

use crate::error::ApiError;
use crate::forge_io::writer::WriteError;

/// A Product in its Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductAt {
    pub workspace: i64,
    pub product: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    /// The release does not start; the sentence is for the person.
    #[error("{0}")]
    Refused(String),
    /// A forge write that no step answers for: the Product only observes.
    #[error(transparent)]
    Write(#[from] WriteError),
    /// The forge client of the Connection could not be built.
    #[error(transparent)]
    Connect(#[from] ApiError),
    #[error("the system has no random source")]
    NoRandom,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}
