use async_trait::async_trait;
use bauherr_core::lifecycle::Config;
use bauherr_core::stages::Effect;
use tokio::sync::SemaphorePermit;

use super::{Engine, lifecycle_config};
use crate::mirror::BoxError;

#[async_trait]
impl crate::mirror::Engine for Engine {
    async fn config_for(&self, record_id: i64) -> Result<Config, BoxError> {
        Ok(lifecycle_config(&self.core.pool, record_id).await?)
    }

    async fn advance(&self, record_id: i64) -> Result<(), BoxError> {
        Ok(Self::advance(self, record_id).await?)
    }

    async fn write_status(&self, record_id: i64) -> Result<(), BoxError> {
        Ok(self.run_effects(record_id, &[Effect::Status]).await?)
    }

    async fn slot(&self) -> Option<SemaphorePermit<'_>> {
        self.core.slots.acquire().await.ok()
    }
}
