use bauherr_core::lifecycle::Role;
use bauherr_core::limits::read::{Issue, Text};
use bauherr_core::runs::errors::RunError;
use bauherr_core::runs::schema::MAX_CAPACITY;
use serde::Serialize;
use serde_json::Value;

use super::input::{TRIMMED, optional_text, read};
use super::{Agent, Deps, Result};

#[derive(Serialize)]
pub(super) struct Connected {
    session: String,
    role: Role,
    capacity: i64,
}

struct Input {
    role: Role,
    label: Option<String>,
    capacity: Option<i64>,
    client_session: Option<String>,
    model: Option<String>,
    instance: Option<String>,
}

fn is_client_session(text: &str) -> bool {
    (8..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn input(raw: &Value) -> Result<Input, Vec<Issue>> {
    const KEYS: [&str; 6] = [
        "role",
        "label",
        "capacity",
        "clientSession",
        "model",
        "instance",
    ];
    read(raw, &KEYS, |r, d| {
        let role = r.field(d, "role", |r, v| r.choice(v, Role::WORDS));
        let label = optional_text(r, d, "label", Text::ID.max(64));
        let capacity = r.field(d, "capacity", |r, v| r.optional(v, |r, v| r.int(v, &[])));
        let client_session = r.field(d, "clientSession", |r, v| {
            r.optional(v, |r, v| {
                r.matching(v, TRIMMED, is_client_session, "/^[A-Za-z0-9_-]{8,64}$/")
            })
        });
        let model = optional_text(r, d, "model", Text::ID.max(100));
        let instance = optional_text(r, d, "instance", Text::ID.max(64));
        Some(Input {
            role: role?,
            label: label?,
            capacity: capacity?,
            client_session: client_session?,
            model: model?,
            instance: instance?,
        })
    })
}

/// Registers the session of this key, role and instance, or refreshes the one that is there.
pub(super) async fn run(deps: &Deps<'_>, agent: Agent, raw: &Value) -> Result<Connected> {
    let input = input(raw)?;
    let Some(client_session) = input.client_session else {
        return Err(RunError::ClientSessionMissing(
            "Pass clientSession: run printenv CLAUDE_CODE_SESSION_ID in your shell and call connect again \
             with its value."
                .to_owned(),
        )
        .into());
    };
    let capacity = input.capacity.unwrap_or(1).clamp(1, MAX_CAPACITY);
    let instance = input
        .instance
        .map(|id| format!(":{id}"))
        .unwrap_or_default();
    let client_key = format!("key-{}:{}{instance}", agent.key_id, input.role);
    let session = sqlx::query_scalar(
        "INSERT INTO agent_sessions (workspace_id, public_id, owner_id, agent_key_id, role, label, capacity,
           client_session, client_key, model, connected_at, last_seen_at)
         SELECT $1, gen_random_uuid()::text, k.owner_id, k.id, $3, $4, $5, $6, $7, $8, $9, $9
         FROM agent_keys k WHERE k.id = $2
         ON CONFLICT (workspace_id, owner_id, client_key) DO UPDATE SET label = EXCLUDED.label,
           capacity = EXCLUDED.capacity, client_session = EXCLUDED.client_session,
           model = coalesce(EXCLUDED.model, agent_sessions.model), connected_at = EXCLUDED.connected_at,
           last_seen_at = EXCLUDED.last_seen_at, disconnected_at = NULL, end_reason = NULL, updated_at = now()
         RETURNING public_id",
    )
    .bind(agent.workspace)
    .bind(agent.key_id)
    .bind(input.role.as_str())
    .bind(input.label)
    .bind(capacity)
    .bind(client_session)
    .bind(client_key)
    .bind(input.model)
    .bind(deps.state.clock.now())
    .fetch_one(&deps.state.pool)
    .await?;
    Ok(Connected {
        session,
        role: input.role,
        capacity,
    })
}
