//! Rows and invariants of Workspaces, Products, Connections, repositories, ticket sources and the audit
//! log. Every function enforces what the Payload hooks and access rules enforced; the handlers in
//! `api::settings` only parse a form, call one of them and shape the answer.

pub mod archive;
pub mod audit;
pub mod connections;
pub mod guards;
pub mod llm;
pub mod path_sets;
pub mod products;
pub mod remove;
pub mod sections;
pub mod views;
pub mod workspaces;

mod error;
mod form;

use chrono::{DateTime, Utc};
use sqlx::PgPool;

pub use error::{Error, FieldError, Result};
pub use form::Form;

use crate::config::Keys;
use crate::gateway::Gateway;

/// What a settings write needs besides its rows: the pool, the keys that seal secrets, the gateway to
/// keep in step, and the time.
#[derive(Clone, Copy)]
pub struct Services<'a> {
    pub pool: &'a PgPool,
    pub keys: &'a Keys,
    pub gateway: &'a Gateway,
    pub now: DateTime<Utc>,
}

pub(crate) fn unique_violation(error: &sqlx::Error, constraint: &str) -> bool {
    error
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation() && e.constraint() == Some(constraint))
}
