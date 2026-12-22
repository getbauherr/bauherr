#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

#[path = "store/changes.rs"]
mod changes;
#[path = "store/events.rs"]
mod events;
#[path = "store/memory.rs"]
mod memory;
#[path = "store/patch.rs"]
mod patch;
#[path = "store/records.rs"]
mod records;
#[path = "store/support.rs"]
mod support;
