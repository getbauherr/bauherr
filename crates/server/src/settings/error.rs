use std::collections::BTreeMap;

use crate::error::ApiError;
use crate::gateway::GatewayError;
use crate::secrets::SecretError;

/// One form field that needs attention; `path` is the field name the form uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub path: String,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Fields that do not validate.
    #[error("{}", fields_sentence(.0))]
    Fields(Vec<FieldError>),
    /// A refusal with its sentence.
    #[error("{0}")]
    Refused(String),
    #[error("not found")]
    NotFound,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Gateway(#[from] GatewayError),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

fn fields_sentence(fields: &[FieldError]) -> String {
    match fields.len() {
        1 => "1 field needs attention".to_owned(),
        n => format!("{n} fields need attention"),
    }
}

impl Error {
    #[must_use]
    pub fn refused(sentence: impl Into<String>) -> Self {
        Self::Refused(sentence.into())
    }

    #[must_use]
    pub fn field(path: &str, message: &str) -> Self {
        Self::Fields(vec![FieldError {
            path: path.to_owned(),
            message: message.to_owned(),
        }])
    }

    /// The field messages by form field name; `rename` maps a stored name to the form's name.
    #[must_use]
    pub fn fields(&self, rename: &[(&str, &str)]) -> BTreeMap<String, String> {
        let Self::Fields(fields) = self else {
            return BTreeMap::new();
        };
        fields
            .iter()
            .map(|field| {
                let path = rename
                    .iter()
                    .find(|(from, _)| *from == field.path)
                    .map_or(field.path.as_str(), |(_, to)| *to);
                (path.to_owned(), field.message.clone())
            })
            .collect()
    }
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound => Self::NotFound,
            Error::Fields(_) | Error::Refused(_) | Error::Gateway(_) => {
                Self::Invalid(error.to_string())
            }
            Error::Db(error) => error.into(),
            Error::Secret(error) => Self::Internal(Box::new(error)),
            Error::Io(error) => Self::Internal(Box::new(error)),
        }
    }
}
