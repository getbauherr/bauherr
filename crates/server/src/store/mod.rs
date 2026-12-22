//! The tables the lifecycle is stored in: records, events, runs, Memory documents, and the change stamps.

pub mod changes;
pub mod events;
pub mod memory;
pub mod records;
pub mod runs;

use bauherr_core::events::EventError;
use bauherr_core::record::guard::RecordError;

use crate::error::ApiError;

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// A refusal of a store, or the database error behind it. The refusals carry the sentence for the caller.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Record(#[from] RecordError),
    #[error(transparent)]
    Event(#[from] EventError),
    #[error(transparent)]
    Run(#[from] runs::RunError),
    #[error(transparent)]
    Memory(#[from] memory::MemoryError),
    #[error("the system has no random source")]
    NoRandom,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        Self::Internal(Box::new(error))
    }
}

/// Declares a closed set of words as an enum that is stored and serialized as the word.
macro_rules! words {
    ($(#[$meta:meta])* pub enum $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $(#[serde(rename = $word)] $variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }

            pub fn from_word(word: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.as_str() == word)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use words;

/// Reads a text column that holds one word of a closed set.
pub(crate) fn word_of<T>(
    row: &sqlx::postgres::PgRow,
    column: &'static str,
    read: fn(&str) -> Option<T>,
) -> sqlx::Result<T> {
    let text: String = sqlx::Row::try_get(row, column)?;
    read(&text).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: column.to_owned(),
        source: format!("unknown word {text:?}").into(),
    })
}
