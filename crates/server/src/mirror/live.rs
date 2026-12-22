//! The Mirror's neighbours in a running server.

use async_trait::async_trait;
use bauherr_forge::Issue;
use futures_util::future::BoxFuture;
use sqlx::PgConnection;

use super::sources::SourceRow;
use super::store::ItemContext;
use super::{BoxError, Neighbours, Sync, react_to_items};
use crate::relations::sync::sync_relations;
use crate::state::AppState;

/// Intake's part of what follows a sync: Tickets for the new issues of the Mirror.
pub type EnterIssues = for<'a> fn(&'a AppState) -> BoxFuture<'a, Result<(), BoxError>>;

/// Readiness' part of the repository facts: the risk areas the file paths of source `i64` suggest.
pub type SaveRiskSuggestions = for<'a> fn(
    &'a mut PgConnection,
    i64,
    Option<&'a [String]>,
) -> BoxFuture<'a, Result<(), BoxError>>;

/// Relations are synced and the Tickets react through the engine of the state. The two hooks are empty
/// until intake and readiness exist: no Ticket is made of a new issue and no risk area is suggested.
pub struct LiveNeighbours {
    state: AppState,
    pub enter_issues: Option<EnterIssues>,
    pub save_risk_suggestions: Option<SaveRiskSuggestions>,
}

impl LiveNeighbours {
    pub const fn new(state: AppState) -> Self {
        Self {
            state,
            enter_issues: None,
            save_risk_suggestions: None,
        }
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
        match self.save_risk_suggestions {
            Some(save) => save(conn, source, paths).await,
            None => Ok(()),
        }
    }

    async fn after_stored(&self, _source: &SourceRow, items: &[i64]) -> Result<(), BoxError> {
        let state = &self.state;
        if let Some(enter) = self.enter_issues {
            enter(state).await?;
        }
        Ok(react_to_items(&state.pool, &state.engine, state.clock.now(), items).await?)
    }
}
