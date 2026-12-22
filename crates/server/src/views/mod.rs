//! SQL-backed read models. This module holds what the board, ticket and page views share: the row query,
//! SQL fragments, totals, attachments, the time and cost loader, the relation graph, mentions and paging;
//! and the views behind the board, inbox and shell.

pub mod attachments;
pub mod board;
pub(crate) mod borrowed;
pub mod capacity;
pub(crate) mod classified;
pub mod error;
pub mod factory;
pub mod first_look;
pub mod holds;
pub mod inbox;
pub mod instruction_files;
pub mod lanes;
pub mod memory_products;
pub mod messages;
pub mod model_cost;
pub(crate) mod not_started;
pub mod owner;
pub mod paging;
pub mod refs;
pub mod relations;
pub mod rows;
pub mod run;
pub mod sessions;
pub mod someday;
pub(crate) mod sql;
pub mod stats;
pub mod stays;
pub mod ticket;
pub mod ticket_parts;
pub mod ticket_pull;
pub mod ticket_relations;
pub mod time_load;
pub mod totals;
