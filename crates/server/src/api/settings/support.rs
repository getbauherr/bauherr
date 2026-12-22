//! What the write routes of Settings share.

use crate::api::extract::{Access, WorkspaceRef};
use crate::api::forms::FormError;
use crate::error::ApiError;
use crate::settings::guards::NOT_IN_WORKSPACE;
use crate::settings::{Form, Services};
use crate::state::AppState;

pub fn services(state: &AppState) -> Services<'_> {
    Services {
        pool: &state.pool,
        keys: &state.keys,
        gateway: &state.gateway,
        now: state.clock.now(),
    }
}

/// The current Workspace, or the sentence that none is selected.
pub fn workspace(access: &Access) -> Result<&WorkspaceRef, FormError> {
    access.current.as_ref().ok_or_else(FormError::no_workspace)
}

/// A path segment that must be an id; anything else is no such resource.
pub fn id_of(raw: &str) -> Result<i64, ApiError> {
    raw.parse().map_err(|_| ApiError::NotFound)
}

pub fn trimmed<'a>(form: &'a Form, key: &str) -> &'a str {
    form.text(key).trim()
}

/// A number the form holds; text that is none cannot name a row of the Workspace.
pub fn number(text: &str) -> Result<i64, FormError> {
    text.trim()
        .parse()
        .map_err(|_| FormError::sentence(NOT_IN_WORKSPACE))
}

/// `Number(text) || undefined` of the forms: empty, zero or not a number mean none.
pub fn optional_id(text: &str) -> Option<i64> {
    text.trim().parse().ok().filter(|id| *id != 0)
}

/// The ids a repeated field holds.
pub fn numbers(form: &Form, key: &str) -> Result<Vec<i64>, FormError> {
    form.all(key).iter().map(|text| number(text)).collect()
}
