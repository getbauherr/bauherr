//! Intake on the server: which forge issues become Tickets, pacing of backlog Briefs, reminders to reporters
//! and the sweep that runs them (`core/intake/*.ts`, `jobs/intake.ts`).

mod adopt;
mod candidates;
mod connected;
mod enter;
mod facts;
mod held;
mod pacing;
mod sweep;
mod timing;

pub use adopt::{Adoptable, load_adoptions};
pub use candidates::{Classified, ClassifyFilter, classified_all, classified_in};
pub use connected::mark_connected;
pub use enter::{after_stored, enter_issues};
pub use facts::load_intake_facts;
pub use held::{HeldItem, held_items};
pub use pacing::{parked_near, resume_parked, start_refusal};
pub use sweep::{Sweep, sweep};
pub use timing::remind_reporters;

use crate::engine::EngineError;
use crate::mirror::MirrorError;
use crate::store::StoreError;

/// What stopped an intake step: the database, a store, the engine or the Mirror's reactions.
#[derive(Debug, thiserror::Error)]
pub enum IntakeError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Mirror(#[from] MirrorError),
}

pub type Result<T, E = IntakeError> = std::result::Result<T, E>;
