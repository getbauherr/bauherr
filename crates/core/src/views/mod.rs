//! Read-model rules: how events, runs and tickets read as words, marks, statuses and figures.

pub mod activity;
pub mod card_meta;
pub mod cost_view;
pub mod decision;
pub mod failures;
pub mod insights;
pub mod instruction_files;
pub mod iso;
pub mod labels;
pub mod model_cost;
pub mod positions;
pub mod reorder;
pub mod run_feed;
pub mod run_health;
pub mod stages;
pub mod status;
pub mod time_split;
pub mod timeline;
mod ts;

/// A sum that starts from positive zero, as the TypeScript reduce does: an empty sum is `0`, not `-0`.
pub(crate) fn fsum(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0.0, |sum, value| sum + value)
}
