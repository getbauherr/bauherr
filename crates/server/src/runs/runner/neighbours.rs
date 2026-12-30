use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use super::{BoxError, Neighbours, Parts};
use crate::mirror::OwnWrites;
use crate::requests::hand_over;
use crate::runs::tools::Deps;
use crate::runs::tools::pack::context_pack;
use crate::state::AppState;
use crate::store::runs::Run;

/// The run tools and the request comments of a running process.
pub struct LiveNeighbours(AppState);

#[async_trait]
impl Neighbours for LiveNeighbours {
    async fn pack(&self, run: &Run) -> Result<Value, BoxError> {
        let deps = Deps {
            state: &self.0,
            engine: &self.0.engine,
        };
        let pack = context_pack(&deps, run, false).await?;
        Ok(serde_json::to_value(pack)?)
    }

    async fn hand_over(&self, run: &Run) -> Result<Vec<Value>, BoxError> {
        let comments = hand_over(&self.0.pool, run.record_id, run.id).await?;
        Ok(comments
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<_, _>>()?)
    }
}

impl Parts {
    /// The parts of a running process: its engine, its Mirror, its forge clients and its run tools.
    pub fn of(state: &AppState) -> Self {
        Self {
            engine: state.engine.clone(),
            mirror: Arc::new(OwnWrites::new(state.pool.clone())),
            connector: state.connector.clone(),
            neighbours: Arc::new(LiveNeighbours(state.clone())),
        }
    }
}
