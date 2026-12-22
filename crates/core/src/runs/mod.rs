//! Run rules: statuses, steps, tiers, errors, proof forms, ask options and cost attribution.

pub mod ask;
pub mod attach;
pub mod cost;
pub mod errors;
pub mod role_view;
pub mod schema;
pub mod steps;
pub mod tiers;

/// A fixed pattern, compiled; `None` only if the pattern is wrong, which the tests rule out.
pub(crate) fn pattern(source: &str) -> Option<fancy_regex::Regex> {
    fancy_regex::Regex::new(source).ok()
}
