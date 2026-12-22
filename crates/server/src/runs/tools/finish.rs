use bauherr_core::limits::read::Text;
use bauherr_core::stages::Problem;
use serde::Serialize;
use serde_json::Value;

use super::input::{lease, optional_text, read};
use super::{Agent, Deps, Result, Status, own_run};
use crate::engine::SubmitResult;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub(super) enum Submitted {
    Accepted,
    Retry { problems: Vec<Problem> },
    Failed { problems: Vec<Problem> },
}

/// Hands in the result of the run: accepted, or the problems to fix in the one turn left.
pub(super) async fn submit(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Submitted> {
    let (lease, result) = read(raw, &["runId", "leaseToken", "result"], |r, d| {
        let lease = lease(r, d);
        let result = r.field(d, "result", |r, v| {
            if v.is_none() {
                r.expected("nonoptional, received undefined");
            }
            v.cloned()
        });
        Some((lease?, result?))
    })?;
    own_run(&deps.state.pool, agent, lease.run_id).await?;
    let taken = deps
        .engine
        .submit(lease.run_id, &lease.token, &result)
        .await?;
    Ok(match taken {
        SubmitResult::Accepted => Submitted::Accepted,
        SubmitResult::Retry { problems } => Submitted::Retry { problems },
        SubmitResult::Failed { problems } => Submitted::Failed { problems },
    })
}

/// Gives the run back, or parks the Ticket on `need`.
pub(super) async fn release(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Status> {
    let (lease, need) = read(raw, &["runId", "leaseToken", "need"], |r, d| {
        let lease = lease(r, d);
        let need = optional_text(r, d, "need", Text::ID.max(120));
        Some((lease?, need?))
    })?;
    own_run(&deps.state.pool, agent, lease.run_id).await?;
    deps.engine
        .release_run(lease.run_id, &lease.token, need.as_deref())
        .await?;
    Ok(Status::of("released"))
}
