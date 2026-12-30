use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;
use ts_rs::TS;

pub type Result<T, E = ApiError> = std::result::Result<T, E>;

/// The answer of a typed action: `{}` when done, `error` with the sentence of a refusal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ActionResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

impl ActionResult {
    #[must_use]
    pub fn refused(sentence: impl Into<String>) -> Self {
        Self {
            error: Some(sentence.into()),
        }
    }
}

/// The error of the server crate. As a response: `port/design/api.md` 1.2.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// No access, or no such thing: 404 without a body, never 403.
    #[error("not found")]
    NotFound,
    /// No valid session: 401.
    #[error("Sign in first.")]
    Unauthorized,
    /// Input that does not validate: 400 with the sentence.
    #[error("{0}")]
    Invalid(String),
    /// Someone changed it first: 409 with the sentence.
    #[error("{0}")]
    Stale(String),
    /// A refusal with its own status and sentence (410, 413, 415, 429, 502).
    #[error("{1}")]
    Refused(StatusCode, String),
    /// Logged; answered as 500 without the cause.
    #[error(transparent)]
    Internal(#[from] Box<dyn std::error::Error + Send + Sync>),
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::Stale(_) => StatusCode::CONFLICT,
            Self::Refused(status, _) => *status,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(Box::new(error))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let sentence = match &self {
            Self::NotFound => return status.into_response(),
            Self::Internal(error) => {
                tracing::error!(%error, "request failed");
                "Something went wrong.".to_owned()
            }
            other => other.to_string(),
        };
        (status, Json(json!({ "error": sentence }))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;

    use super::*;

    async fn answer(error: ApiError) -> (StatusCode, String) {
        let response = error.into_response();
        let status = response.status();
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn every_error_answers_with_its_status_and_sentence() {
        let cases = [
            (ApiError::NotFound, 404, ""),
            (ApiError::Unauthorized, 401, r#"{"error":"Sign in first."}"#),
            (
                ApiError::Invalid("Send a title.".into()),
                400,
                r#"{"error":"Send a title."}"#,
            ),
            (
                ApiError::Stale("Someone decided this first.".into()),
                409,
                r#"{"error":"Someone decided this first."}"#,
            ),
            (
                ApiError::Refused(StatusCode::GONE, "The link has expired.".into()),
                410,
                r#"{"error":"The link has expired."}"#,
            ),
            (
                ApiError::from(sqlx::Error::PoolTimedOut),
                500,
                r#"{"error":"Something went wrong."}"#,
            ),
        ];
        for (error, status, body) in cases {
            assert_eq!(
                answer(error).await,
                (StatusCode::from_u16(status).unwrap(), body.to_owned())
            );
        }
    }
}
