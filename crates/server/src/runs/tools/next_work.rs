use bauherr_core::lifecycle::Role;
use bauherr_core::limits::read::Text;
use bauherr_core::runs::errors::RunError;
use serde::Serialize;
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, PgConnection, Row};

use super::input::{read, text};
use super::pack::{ContextPack, context_pack, module_of};
use super::{Agent, Deps, Result};
use crate::db;
use crate::runs::leases::{ClaimInput, Claimed, Executor, claim};
use crate::store::word_of;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Next {
    Idle,
    AtCapacity {
        holding: Vec<i64>,
        capacity: i32,
    },
    #[serde(rename_all = "camelCase")]
    Work {
        run_id: i64,
        lease_token: String,
        context: Box<ContextPack>,
    },
}

enum Slot {
    Idle,
    Full { holding: Vec<i64>, capacity: i32 },
    Claimed(Box<Claimed>),
}

struct Polling {
    role: Role,
    capacity: i32,
    client_session: Option<String>,
}

impl FromRow<'_, PgRow> for Polling {
    fn from_row(row: &PgRow) -> sqlx::Result<Self> {
        Ok(Self {
            role: word_of(row, "role", Role::from_word)?,
            capacity: row.try_get("capacity")?,
            client_session: row.try_get("client_session")?,
        })
    }
}

async fn claim_within_capacity(deps: &Deps<'_>, agent: Agent, session: &str) -> Result<Slot> {
    let now = deps.state.clock.now();
    db::transaction(&deps.state.pool, async |conn: &mut PgConnection| {
        let seen: Option<Polling> = sqlx::query_as(
            "UPDATE agent_sessions SET last_seen_at = $4, updated_at = now()
             WHERE public_id = $1 AND workspace_id = $2 AND agent_key_id = $3 AND disconnected_at IS NULL
             RETURNING role, capacity, client_session",
        )
        .bind(session)
        .bind(agent.workspace)
        .bind(agent.key_id)
        .bind(now)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(seen) = seen else {
            return Err(RunError::SessionNotFound(format!(
                "Session {session} is unknown or closed: call connect again."
            ))
            .into());
        };
        let holding: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM stage_runs WHERE leased_by = $1 AND workspace_id = $2 AND status = 'claimed'
               AND lease_expires_at > $3 ORDER BY id",
        )
        .bind(session)
        .bind(agent.workspace)
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
        if holding.len() >= usize::try_from(seen.capacity).unwrap_or(0) {
            return Ok(Slot::Full {
                holding,
                capacity: seen.capacity,
            });
        }
        let input = ClaimInput {
            workspace: agent.workspace,
            role: seen.role,
            by: session,
            now,
            executor: Some(Executor::Session),
            client_session: seen.client_session.as_deref(),
        };
        Ok(claim(conn, &input).await?.map_or(Slot::Idle, |claimed| Slot::Claimed(Box::new(claimed))))
    })
    .await
}

/// Claims the next queued run for the role of the session, within its capacity, and packs its context.
/// A run of a stage no module works in is given back before the refusal is answered.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Next> {
    let session = read(raw, &["session"], |r, d| {
        text(r, d, "session", Text::FILLED.max(100))
    })?;
    let Claimed { run, token } = match claim_within_capacity(deps, agent, &session).await? {
        Slot::Idle => return Ok(Next::Idle),
        Slot::Full { holding, capacity } => return Ok(Next::AtCapacity { holding, capacity }),
        Slot::Claimed(claimed) => *claimed,
    };
    if let Err(missing) = module_of(&run) {
        deps.engine
            .release_run(run.id, token.expose(), None)
            .await?;
        return Err(missing.into());
    }
    Ok(Next::Work {
        run_id: run.id,
        lease_token: token.expose().to_owned(),
        context: Box::new(context_pack(deps, &run, true).await?),
    })
}
