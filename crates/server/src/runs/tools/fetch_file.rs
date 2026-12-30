use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bauherr_core::runs::errors::RunError;
use serde::Serialize;
use serde_json::Value;

use super::input::{lease, positive, read};
use super::{Agent, Deps, Result, own_run};
use crate::conversations::store::comment_file_of;
use crate::runs::leases::authorize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Fetched {
    name: String,
    content_type: String,
    bytes: usize,
    base64: String,
}

/// The content of a file on a comment of the ticket of the run.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Fetched> {
    let (lease, file_id) = read(raw, &["runId", "leaseToken", "fileId"], |r, d| {
        let lease = lease(r, d);
        let file_id = positive(r, d, "fileId");
        Some((lease?, file_id?))
    })?;
    let pool = &deps.state.pool;
    own_run(pool, agent, lease.run_id).await?;
    let mut conn = pool.acquire().await?;
    let run = authorize(&mut conn, lease.run_id, &lease.token).await?;
    let Some(file) = comment_file_of(&mut *conn, run.record_id, file_id).await? else {
        return Err(RunError::FileNotFound(format!(
            "File {file_id} is not on a comment of this ticket: use an id from commentFiles."
        ))
        .into());
    };
    Ok(Fetched {
        name: file.name,
        content_type: file.content_type,
        bytes: file.content.len(),
        base64: STANDARD.encode(&file.content),
    })
}
