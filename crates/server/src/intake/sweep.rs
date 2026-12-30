use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::{Result, enter_issues, remind_reporters, resume_parked};
use crate::engine::Engine;
use crate::forge_io::writer::ForgeWriter;
use crate::mirror::{Engine as Reactions, react_to_open_records};

/// What the intake sweep works with.
pub struct Sweep<'a> {
    pub pool: &'a PgPool,
    pub engine: &'a Engine,
    pub reactions: &'a dyn Reactions,
    pub writer: Option<&'a ForgeWriter>,
}

/// The job `intake-sweep`: enter issues, let open Tickets react to the Mirror, remind reporters, resume
/// parked Tickets, send what waited on a hold. Returns how many Tickets entered.
pub async fn sweep(deps: &Sweep<'_>, now: DateTime<Utc>) -> Result<usize> {
    let entered = enter_issues(deps.pool, deps.engine, now).await?.len();
    react_to_open_records(deps.pool, deps.reactions, now).await?;
    remind_reporters(deps.pool, deps.engine, deps.writer, now).await?;
    resume_parked(deps.pool, deps.engine).await?;
    deps.engine.send_held().await?;
    Ok(entered)
}
