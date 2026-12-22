use axum::http::StatusCode;
use bauherr_core::requests::{CommentRefused, RequestError};

use crate::error::ApiError;
use crate::forge_io::writer::WriteError;
use crate::state::LlmError;
use crate::store::StoreError;

pub type Result<T, E = RequestsError> = std::result::Result<T, E>;

/// Why a request action did not happen. The refusals carry the sentence for the person.
#[derive(Debug, thiserror::Error)]
pub enum RequestsError {
    #[error(transparent)]
    Request(#[from] RequestError),
    #[error(transparent)]
    Comment(#[from] CommentRefused),
    #[error(transparent)]
    Model(#[from] LlmError),
    #[error(transparent)]
    Write(#[from] WriteError),
    /// A message or file the conversation store refused, with its own status.
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("the request skill cannot be read: {0}")]
    Skill(#[from] std::io::Error),
}

/// `RequestError` and a refused comment answer 400, the model and the forge 502, a refused upload its own
/// status.
impl From<RequestsError> for ApiError {
    fn from(error: RequestsError) -> Self {
        match error {
            RequestsError::Request(refusal) => Self::Invalid(refusal.to_string()),
            RequestsError::Comment(refusal) => Self::Invalid(refusal.to_string()),
            RequestsError::Model(failure) => {
                Self::Refused(StatusCode::BAD_GATEWAY, failure.to_string())
            }
            RequestsError::Write(failure) => {
                Self::Refused(StatusCode::BAD_GATEWAY, failure.to_string())
            }
            RequestsError::Api(api) => api,
            other => Self::Internal(Box::new(other)),
        }
    }
}
