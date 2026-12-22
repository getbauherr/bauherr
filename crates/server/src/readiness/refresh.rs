use async_trait::async_trait;
use bauherr_forge::ForgeRead;
use sqlx::PgPool;

use super::last_check::{LastCheck, save_last_check};
use super::release_facts::refresh_release_facts;
use crate::clock::Clock;
use crate::forge_io::limits::hold_of;
use crate::forge_io::reader::reader_for;
use crate::mirror::facts::refresh_facts;
use crate::mirror::map::error_text;
use crate::mirror::sources::{SourceRow, live_sources};
use crate::mirror::{BoxError, Neighbours};
use crate::state::Forges;
use bauherr_core::views::iso::iso;

/// The release state the daily check brings up to date once the facts are read: the releases area.
#[async_trait]
pub trait ReleaseStateRefresh: Send + Sync {
    async fn refresh_release_state(
        &self,
        source: &SourceRow,
        forge: &dyn ForgeRead,
    ) -> Result<(), BoxError>;
}

/// Everything the daily check needs from the rest of the server.
pub struct Refresh<'a> {
    pub pool: &'a PgPool,
    pub forges: &'a dyn Forges,
    pub neighbours: &'a dyn Neighbours,
    pub release_state: &'a dyn ReleaseStateRefresh,
    pub clock: &'a dyn Clock,
}

/// How many sources were read, and why the others were not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub checked: usize,
    pub errors: Vec<String>,
}

async fn check_source(deps: &Refresh<'_>, source: &SourceRow) -> Option<String> {
    let read = async {
        let forge = reader_for(deps.forges, source.connection)
            .await
            .map_err(|error| error_text(&error))?;
        if let Some(error) = refresh_facts(
            deps.pool,
            source,
            forge.as_ref(),
            deps.neighbours,
            deps.clock.now(),
        )
        .await
        {
            return Err(error);
        }
        refresh_release_facts(deps.pool, source.id, &source.repo, forge.as_ref())
            .await
            .map_err(|error| error_text(&error))?;
        deps.release_state
            .refresh_release_state(source, forge.as_ref())
            .await
            .map_err(|error| error_text(&error))
    };
    read.await.err()
}

/// Reads the facts, the release facts and the release state of every live ticket source, or of the one
/// Product `only` names (a person asked: a hold on the forge is ignored). Each source's outcome is stored as
/// its last check; the facts of a source that failed stay as they were.
///
/// # Errors
///
/// A database error.
pub async fn refresh_readiness(
    deps: &Refresh<'_>,
    only: Option<(i64, i64)>,
) -> sqlx::Result<Refreshed> {
    let mut result = Refreshed::default();
    let sources = live_sources(deps.pool).await?;
    for source in sources.iter().filter(|source| {
        only.is_none_or(|(workspace, product)| {
            source.workspace == workspace && source.product == product
        })
    }) {
        if only.is_none()
            && hold_of(deps.pool, source.connection, deps.clock.now())
                .await?
                .is_some()
        {
            continue;
        }
        let at = deps.clock.now();
        let error = check_source(deps, source).await;
        let check = LastCheck {
            at: iso(&at),
            error: error.clone(),
        };
        save_last_check(deps.pool, source.id, &check).await?;
        match error {
            None => result.checked += 1,
            Some(text) => result.errors.push(format!("{}: {text}", source.repo)),
        }
    }
    Ok(result)
}
