//! SQL-backed read models. This module holds what the board, ticket and page views share: the row query,
//! SQL fragments, totals, attachments, the time and cost loader, the relation graph, mentions and paging;
//! and the views behind the board, inbox and shell.

pub mod attachments;
pub mod board;
pub mod capacity;
pub(crate) mod classified;
pub mod error;
pub mod factory;
pub mod first_look;
pub mod holds;
pub mod inbox;
pub mod lanes;
pub mod memory_products;
pub(crate) mod not_started;
pub mod owner;
pub mod paging;
pub mod refs;
pub mod relations;
pub mod rows;
pub mod someday;
pub(crate) mod sql;
pub mod stats;
pub mod stays;
pub mod time_load;
pub mod totals;
