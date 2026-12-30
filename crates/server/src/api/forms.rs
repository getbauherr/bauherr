//! What a form route answers with, the body it reads, and how a failure becomes either.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::auth::people::{
    ACCOUNT_CHANGED, EMAIL_INVALID, EMAIL_TAKEN, FORGE_LOGIN_TAKEN, ONE_ASSIGNMENT_PER_WORKSPACE,
    ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS, PRODUCTS_OF_ANOTHER_WORKSPACE, VALUE_TAKEN,
};
use crate::error::ApiError;
use crate::gateway::GatewayError;
use crate::settings::{self, Form};

pub const NO_WORKSPACE: &str = "No Workspace selected.";

/// The answer of every settings form: HTTP 200, whether it saved or refused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct FormState {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub saved: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fields: Option<BTreeMap<String, String>>,
    /// A secret shown once, or a note for the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notice: Option<String>,
    /// Where the page goes next, replacing the `redirect()` of the former server action.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub redirect: Option<String>,
}

impl FormState {
    #[must_use]
    pub fn saved() -> Self {
        Self {
            saved: Some(true),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn notice(notice: impl Into<String>) -> Self {
        Self {
            notice: Some(notice.into()),
            ..Self::saved()
        }
    }

    #[must_use]
    pub fn redirect(to: impl Into<String>) -> Self {
        Self {
            redirect: Some(to.into()),
            ..Self::saved()
        }
    }

    #[must_use]
    pub fn error(sentence: impl Into<String>) -> Self {
        Self {
            error: Some(sentence.into()),
            ..Self::default()
        }
    }

    /// The fields that need attention, with the count sentence as `error`.
    #[must_use]
    pub fn fields(fields: BTreeMap<String, String>) -> Self {
        let error = match fields.len() {
            1 => "1 field needs attention".to_owned(),
            n => format!("{n} fields need attention"),
        };
        Self {
            error: Some(error),
            fields: Some(fields),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn field(path: &str, message: &str) -> Self {
        Self::fields(BTreeMap::from([(path.to_owned(), message.to_owned())]))
    }
}

impl IntoResponse for FormState {
    fn into_response(self) -> Response {
        Json(self).into_response()
    }
}

/// How a form handler fails: with a state the page shows, or with a response of its own (404, 500).
#[derive(Debug)]
pub enum FormError {
    Shown(FormState),
    Api(ApiError),
}

pub type FormResult = Result<FormState, FormError>;

impl FormError {
    #[must_use]
    pub fn sentence(sentence: impl Into<String>) -> Self {
        Self::Shown(FormState::error(sentence))
    }

    #[must_use]
    pub fn no_workspace() -> Self {
        Self::sentence(NO_WORKSPACE)
    }

    /// A settings failure whose field names the form spells differently: `rename` maps stored to form names.
    #[must_use]
    pub fn renamed(error: settings::Error, rename: &[(&str, &str)]) -> Self {
        match error {
            settings::Error::Fields(_) => Self::Shown(FormState::fields(error.fields(rename))),
            other => other.into(),
        }
    }

    /// A refusal of an account write on the field Payload named for it; any other sentence stands alone.
    #[must_use]
    pub fn account(error: ApiError) -> Self {
        let (ApiError::Invalid(sentence) | ApiError::Stale(sentence)) = &error else {
            return error.into();
        };
        let path = match sentence.as_str() {
            ACCOUNT_CHANGED => "id",
            EMAIL_TAKEN | EMAIL_INVALID => "email",
            VALUE_TAKEN => "oidcSubject",
            FORGE_LOGIN_TAKEN => "githubLogin",
            ONE_ASSIGNMENT_PER_WORKSPACE
            | PRODUCTS_OF_ANOTHER_WORKSPACE
            | ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS => "assignments",
            _ => return error.into(),
        };
        Self::Shown(FormState::field(path, sentence))
    }
}

impl From<settings::Error> for FormError {
    fn from(error: settings::Error) -> Self {
        match error {
            settings::Error::Fields(_) => Self::Shown(FormState::fields(error.fields(&[]))),
            settings::Error::Refused(sentence) => Self::sentence(sentence),
            settings::Error::Gateway(error) => Self::sentence(error.to_string()),
            other => Self::Api(other.into()),
        }
    }
}

impl From<GatewayError> for FormError {
    fn from(error: GatewayError) -> Self {
        Self::sentence(error.to_string())
    }
}

impl From<ApiError> for FormError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Invalid(sentence) | ApiError::Stale(sentence) => Self::sentence(sentence),
            other => Self::Api(other),
        }
    }
}

impl From<sqlx::Error> for FormError {
    fn from(error: sqlx::Error) -> Self {
        Self::Api(error.into())
    }
}

impl IntoResponse for FormError {
    fn into_response(self) -> Response {
        match self {
            Self::Shown(state) => state.into_response(),
            Self::Api(error) => error.into_response(),
        }
    }
}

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

/// The body a JSON route read: `None` when it does not fit; one over the limit is refused with 413.
pub fn read_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<Option<T>, ApiError> {
    match body {
        Ok(Json(body)) => Ok(Some(body)),
        Err(JsonRejection::BytesRejection(bytes))
            if bytes.status() == StatusCode::PAYLOAD_TOO_LARGE =>
        {
            Err(too_large())
        }
        Err(_) => Ok(None),
    }
}

fn too_large() -> ApiError {
    ApiError::Refused(
        StatusCode::PAYLOAD_TOO_LARGE,
        "The request body is too large.".to_owned(),
    )
}

/// The JSON body of a form route: an object of raw strings, a repeated field an array of strings.
pub struct FormBody(pub Form);

impl<S: Send + Sync> FromRequest<S> for FormBody {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let invalid = || ApiError::Invalid("Send the form as a JSON object of text.".to_owned());
        let Json(body) = Json::<Map<String, Value>>::from_request(request, state)
            .await
            .map_err(|rejection| match rejection {
                JsonRejection::BytesRejection(bytes)
                    if bytes.status() == StatusCode::PAYLOAD_TOO_LARGE =>
                {
                    too_large()
                }
                _ => invalid(),
            })?;
        let mut values = BTreeMap::new();
        for (key, value) in body {
            let list = match value {
                Value::Null => continue,
                Value::String(text) => vec![text],
                Value::Array(items) => items
                    .into_iter()
                    .map(|item| item.as_str().map(str::to_owned).ok_or_else(invalid))
                    .collect::<Result<_, _>>()?,
                _ => return Err(invalid()),
            };
            values.insert(key, list);
        }
        Ok(Self(Form::new(values)))
    }
}
