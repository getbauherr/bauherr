use bauherr_core::limits::read::{Issue, Reader};
use bauherr_core::requests::RequestComment;
use bauherr_core::runs::steps::{CriteriaChecks, StepInput, read_checks, read_step};
use serde::Serialize;
use serde_json::Value;

use super::handover::hand_over;
use super::input::{Lease, lease, read};
use super::{Agent, Deps, Result, own_run};
use crate::api::iso;
use crate::runs::leases::{self, Heartbeat};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceData {
    new_comments: Vec<RequestComment>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Beat {
    lease_expires_at: Option<String>,
    reference_data: ReferenceData,
}

struct Input {
    lease: Lease,
    step: Option<StepInput>,
    criteria: Option<CriteriaChecks>,
}

fn part<T>(
    r: &mut Reader,
    value: Option<&Value>,
    read: fn(&Value) -> Result<T, Vec<Issue>>,
) -> Option<T> {
    match read(value?) {
        Ok(part) => Some(part),
        Err(issues) => {
            for issue in issues {
                let path: Vec<&str> = issue.path.iter().map(String::as_str).collect();
                r.issue_at(&path, issue.message);
            }
            None
        }
    }
}

fn input(raw: &Value) -> Result<Input, Vec<Issue>> {
    read(raw, &["runId", "leaseToken", "step", "criteria"], |r, d| {
        let lease = lease(r, d);
        let step = r.field(d, "step", |r, v| {
            r.optional(v, |r, v| part(r, v, read_step))
        });
        let criteria = r.field(d, "criteria", |r, v| {
            r.optional(v, |r, v| part(r, v, read_checks))
        });
        Some(Input {
            lease: lease?,
            step: step?,
            criteria: criteria?,
        })
    })
}

/// Extends the lease, notes the step and the checks, and hands over the comments no run has seen.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Beat> {
    let input = input(raw)?;
    let pool = &deps.state.pool;
    let Lease { run_id, token } = input.lease;
    own_run(pool, agent, run_id).await?;
    let beat = Heartbeat {
        now: deps.state.clock.now(),
        step: input.step.as_ref(),
        criteria: input.criteria.as_ref(),
    };
    let run = leases::heartbeat(&mut *pool.acquire().await?, run_id, &token, beat).await?;
    let new_comments = hand_over(pool, run.record_id, run.id).await?;
    Ok(Beat {
        lease_expires_at: run.lease_expires_at.map(iso),
        reference_data: ReferenceData { new_comments },
    })
}
