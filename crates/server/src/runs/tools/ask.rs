use bauherr_core::events::read_suggestion;
use bauherr_core::limits::read::Text;
use bauherr_core::runs::ask::lint_options;
use serde_json::Value;

use super::input::{lease, read, text};
use super::{Agent, Deps, Result, Status, own_run};
use crate::engine::AgentQuestion;

/// Raises a question to the owner and ends the run. Options that promise a stage move, waiting for
/// another ticket or a factory action are refused.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Status> {
    const KEYS: [&str; 5] = ["runId", "leaseToken", "question", "options", "suggestion"];
    let (lease, question) = read(raw, &KEYS, |r, d| {
        let lease = lease(r, d);
        let text = text(r, d, "question", Text::ID.max(200));
        let options = r.field(d, "options", |r, v| {
            r.texts(v, 2, Some(4), Text::ID.max(100))
        });
        let suggestion = r.field(d, "suggestion", |r, v| r.optional(v, read_suggestion));
        let question = AgentQuestion {
            text: text?,
            options: options?,
            suggestion: suggestion?,
        };
        Some((lease?, question))
    })?;
    own_run(&deps.state.pool, agent, lease.run_id).await?;
    lint_options(&question.options)?;
    deps.engine
        .ask_owner(lease.run_id, &lease.token, question)
        .await?;
    Ok(Status::of("asked"))
}
