//! The refusals of the Retro and of the Memory documents, and how an action or a page answers them.

use axum::http::StatusCode;
use bauherr_core::insights::range::RangeError;
use bauherr_core::retro::RetroError;
use bauherr_forge::ForgeError;

use crate::error::ApiError;
use crate::forge_io::writer::WriteError;
use crate::state::LlmError;
use crate::store::StoreError;
use crate::store::memory::MemoryError as StoredMemoryError;

/// A refusal of the Memory documents; the sentence is what the owner reads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotAllowed(String),
}

impl From<StoredMemoryError> for MemoryError {
    fn from(error: StoredMemoryError) -> Self {
        match error {
            StoredMemoryError::MemoryNotFound(sentence) => Self::NotFound(sentence),
            StoredMemoryError::MemoryInvalid(sentence) => Self::Invalid(sentence),
            StoredMemoryError::NotAllowedToChangeMemory(sentence) => Self::NotAllowed(sentence),
        }
    }
}

/// Why a Retro or Memory call did not go through.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Retro(#[from] RetroError),
    #[error(transparent)]
    Memory(#[from] MemoryError),
    /// A ticket the Retro opens could not be written to the forge.
    #[error(transparent)]
    Write(#[from] WriteError),
    #[error(transparent)]
    Model(#[from] LlmError),
    #[error(transparent)]
    Range(#[from] RangeError),
    #[error(transparent)]
    Forge(#[from] ForgeError),
    /// The forge client of the Connection could not be built.
    #[error(transparent)]
    Connect(ApiError),
    #[error("the retro skill cannot be read: {0}")]
    Skill(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Store(StoreError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Memory(refusal) => Self::Memory(refusal.into()),
            StoreError::Db(error) => Self::Db(error),
            other => Self::Store(other),
        }
    }
}

fn is_refusal(error: &WriteError) -> bool {
    matches!(
        error,
        WriteError::ProductObserving(_)
            | WriteError::TargetNotFound(_)
            | WriteError::WrongItemKind(_)
            | WriteError::HeadMoved(_)
            | WriteError::Held(_)
            | WriteError::Relation(_)
    )
}

impl Error {
    /// The answer of an action: the sentence for a refusal the owner reads, `NotFound` for a missing
    /// Retro, an internal error for the rest.
    pub fn into_action(self) -> Result<String, ApiError> {
        match self {
            Self::Retro(RetroError::NotFound(_)) => Err(ApiError::NotFound),
            Self::Retro(refusal) => Ok(refusal.to_string()),
            Self::Memory(refusal) => Ok(refusal.to_string()),
            Self::Write(refusal) if is_refusal(&refusal) => Ok(refusal.to_string()),
            Self::Model(refusal) => Ok(refusal.to_string()),
            other => Err(ApiError::Internal(Box::new(other))),
        }
    }
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::Retro(RetroError::NotFound(_)) | Error::Memory(MemoryError::NotFound(_)) => {
                Self::NotFound
            }
            Error::Retro(refusal) => Self::Invalid(refusal.to_string()),
            Error::Memory(refusal) => Self::Invalid(refusal.to_string()),
            Error::Write(refusal) if is_refusal(&refusal) => {
                Self::Refused(StatusCode::BAD_GATEWAY, refusal.to_string())
            }
            Error::Model(refusal) => Self::Refused(StatusCode::BAD_GATEWAY, refusal.to_string()),
            other => Self::Internal(Box::new(other)),
        }
    }
}
