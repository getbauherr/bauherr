//! The Mirror's neighbours in a running server.

use async_trait::async_trait;
use bauherr_forge::Issue;
use sqlx::PgConnection;

use super::sources::SourceRow;
use super::store::ItemContext;
use super::{BoxError, Neighbours, Sync};
use crate::intake::{self, IntakeError};
use crate::readiness;
use crate::relations::sync::sync_relations;
use crate::state::AppState;

/// Relations are synced, readiness keeps the risk areas the files suggest, intake makes Tickets of the new
/// issues and the Tickets react through the engine of the state.
pub struct LiveNeighbours {
    state: AppState,
}

impl LiveNeighbours {
    pub const fn new(state: AppState) -> Self {
        Self { state }
    }

    /// What a sync or the refresh of one item runs on.
    pub fn sync(&self) -> Sync<'_> {
        Sync {
            pool: &self.state.pool,
            forges: self.state.forges.as_ref(),
            clock: self.state.clock.as_ref(),
            neighbours: self,
        }
    }
}

#[async_trait]
impl Neighbours for LiveNeighbours {
    async fn sync_relations(
        &self,
        conn: &mut PgConnection,
        context: &ItemContext,
        item: i64,
        issue: &Issue,
    ) -> Result<(), BoxError> {
        Ok(sync_relations(conn, context.workspace, &context.repo, item, issue).await?)
    }

    async fn save_risk_suggestions(
        &self,
        conn: &mut PgConnection,
        source: i64,
        paths: Option<&[String]>,
    ) -> Result<(), BoxError> {
        readiness::save_risk_suggestions(conn, source, paths).await
    }

    async fn after_stored(&self, _source: &SourceRow, items: &[i64]) -> Result<(), BoxError> {
        let state = &self.state;
        let now = state.clock.now();
        match intake::after_stored(&state.pool, &state.engine, &state.engine, now, items).await {
            Err(IntakeError::Mirror(error)) => Err(Box::new(error)),
            done => Ok(done?),
        }
    }
}
