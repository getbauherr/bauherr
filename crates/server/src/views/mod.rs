//! SQL-backed read models. This module holds what the board, ticket and page views share: the row query,
//! SQL fragments, totals, attachments, the time and cost loader, the relation graph, mentions and paging.

pub mod attachments;
pub mod error;
pub mod paging;
pub mod refs;
pub mod relations;
pub mod rows;
pub(crate) mod sql;
pub mod time_load;
pub mod totals;
