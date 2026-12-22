//! The kernel against the TypeScript it was ported from: the files in `vectors/` hold the calls the
//! TypeScript tests make and what the TypeScript answered.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod decisions;
mod events;
mod gates;
mod machine;
mod record;
mod result_schema;
mod stages;
mod support;
