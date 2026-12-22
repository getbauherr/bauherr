//! SQL-backed read models. This module holds what the board, ticket and page views share: the row query,
//! SQL fragments, totals, attachments, the time and cost loader, the relation graph, mentions and paging.

pub mod attachments;
pub(crate) mod borrowed;
pub mod error;
pub mod instruction_files;
pub mod messages;
pub mod model_cost;
pub mod paging;
pub mod refs;
pub mod relations;
pub mod rows;
pub mod run;
pub mod sessions;
pub(crate) mod sql;
pub mod ticket;
pub mod ticket_parts;
pub mod ticket_pull;
pub mod ticket_relations;
pub mod time_load;
pub mod totals;
