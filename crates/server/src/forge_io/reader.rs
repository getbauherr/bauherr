use std::sync::Arc;

use bauherr_forge::ForgeRead;

use crate::error::ApiError;
use crate::state::Forges;

/// What the Mirror, the readiness checks and the history views see of a forge: reads only.
pub type ForgeReader = Arc<dyn ForgeRead>;

/// The read view of the forge Connection `connection_id`; `NotFound` when there is none.
pub async fn reader_for(forges: &dyn Forges, connection_id: i64) -> Result<ForgeReader, ApiError> {
    Ok(forges.forge(connection_id).await?)
}
