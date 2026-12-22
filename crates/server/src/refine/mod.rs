//! The Brief chat: the owner answers the factory's questions or comments on a mockup, the model changes the
//! Brief, and what changed is logged for the page.

mod actions;
mod answer;
mod mockup;
mod turn;

use bauherr_core::decisions::DecisionError;
use bauherr_core::record::guard::RecordError;

pub use self::actions::{
    Actor, RefineResult, answer_brief_question, comment_on_mockup, mirror_refined, retry_refinement,
};
pub use self::answer::{answer_decision, pin_comment, retry_source};
pub use self::mockup::{HtmlMockup, add_mockup_version, latest_html_mockup, writes_mockups};
pub use self::turn::{RefineOutcome, TurnInput, refine_turn};
use crate::engine::EngineError;
use crate::store::StoreError;

/// A refusal the owner reads as a sentence, or the error behind a call.
#[derive(Debug, thiserror::Error)]
pub enum RefineError {
    #[error(transparent)]
    Decision(#[from] DecisionError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl RefineError {
    /// The ticket does not exist.
    fn is_missing(&self) -> bool {
        let record = |error: &StoreError| {
            matches!(error, StoreError::Record(RecordError::RecordNotFound(_)))
        };
        match self {
            Self::Store(error) | Self::Engine(EngineError::Store(error)) => record(error),
            _ => false,
        }
    }

    /// The sentence of a refused decision.
    fn sentence(&self) -> Option<String> {
        match self {
            Self::Decision(refusal) | Self::Engine(EngineError::Decision(refusal)) => {
                Some(refusal.to_string())
            }
            _ => None,
        }
    }
}
