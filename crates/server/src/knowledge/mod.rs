//! The Knowledge index: Markdown of the Workspace's Knowledge repository and the docs of each Product's
//! repository, cut into chunks, kept in `knowledge_chunks`, found by full-text search.

pub mod chunk;
mod index;
mod search;

use sqlx::PgPool;

use crate::clock::Clock;
use crate::state::Forges;

pub use search::Citation;

/// What indexing and searching need: the database, the forge of each connection, the time.
pub struct Knowledge<'a> {
    pub pool: &'a PgPool,
    pub forges: &'a dyn Forges,
    pub clock: &'a dyn Clock,
}
