//! What the settings pages read about people, keys and sessions.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgPool};
use ts_rs::TS;

use crate::api::iso;
use crate::auth::keys::AgentKeyRow as StoredKey;
use crate::settings::audit::AuditRow as StoredAudit;

/// An agent key as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "AgentKeyRow")]
pub struct AgentKeyView {
    pub id: i64,
    pub label: String,
    pub prefix: String,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

impl From<StoredKey> for AgentKeyView {
    fn from(key: StoredKey) -> Self {
        Self {
            id: key.id,
            label: key.label,
            prefix: key.prefix,
            last_used_at: key.last_used_at.map(iso),
            revoked_at: key.revoked_at.map(iso),
        }
    }
}

/// One line of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct AuditRow {
    pub id: i64,
    pub at: String,
    pub kind: String,
    pub actor: String,
}

impl From<StoredAudit> for AuditRow {
    fn from(row: StoredAudit) -> Self {
        Self {
            id: row.id,
            at: iso(row.at),
            kind: row.kind,
            actor: row.actor,
        }
    }
}

/// How long after its last sign of life a session still counts as idle, not silent.
pub const IDLE_WINDOW_MS: i64 = 2 * 60_000;
const SESSION_LIMIT: i64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SessionState {
    Working,
    Idle,
    Silent,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionTicket {
    pub record_id: i64,
    pub number: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRow {
    pub id: i64,
    pub role: String,
    pub label: Option<String>,
    pub key_label: String,
    pub connected_at: String,
    pub last_seen_at: String,
    pub state: SessionState,
    pub capacity: i32,
    pub tickets: Vec<SessionTicket>,
}

#[derive(FromRow)]
struct SessionRecord {
    id: i64,
    role: String,
    label: Option<String>,
    key_label: Option<String>,
    connected_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    closed: bool,
    capacity: i32,
    tickets: Json<Vec<SessionTicket>>,
    seen_recently: bool,
}

/// The newest sessions of an owner in a Workspace with the Tickets each holds a live lease on.
pub async fn agent_sessions(
    db: &PgPool,
    workspace: i64,
    owner: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<SessionRow>> {
    let rows: Vec<SessionRecord> = sqlx::query_as(
        "SELECT a.id, a.role, a.label, k.label AS key_label, a.connected_at, a.last_seen_at, \
           a.disconnected_at IS NOT NULL AS closed, a.capacity, live.tickets, \
           a.last_seen_at >= $4 AS seen_recently \
         FROM agent_sessions a \
         LEFT JOIN agent_keys k ON k.id = a.agent_key_id \
         LEFT JOIN LATERAL ( \
           SELECT coalesce(jsonb_agg(jsonb_build_object('recordId', s.record_id, 'number', r.source_number) \
             ORDER BY s.id), '[]'::jsonb) AS tickets \
           FROM stage_runs s JOIN records r ON r.id = s.record_id \
           WHERE s.workspace_id = a.workspace_id AND s.leased_by = a.public_id AND s.status = 'claimed' \
             AND s.lease_expires_at > $3) live ON true \
         WHERE a.workspace_id = $1 AND a.owner_id = $2 \
         ORDER BY a.connected_at DESC, a.id DESC LIMIT $5",
    )
    .bind(workspace)
    .bind(owner)
    .bind(now)
    .bind(now - chrono::TimeDelta::milliseconds(IDLE_WINDOW_MS))
    .bind(SESSION_LIMIT)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| SessionRow {
            id: row.id,
            role: row.role,
            label: row.label,
            key_label: row.key_label.unwrap_or_default(),
            connected_at: iso(row.connected_at),
            last_seen_at: iso(row.last_seen_at),
            state: if row.closed {
                SessionState::Closed
            } else if !row.tickets.0.is_empty() {
                SessionState::Working
            } else if row.seen_recently {
                SessionState::Idle
            } else {
                SessionState::Silent
            },
            capacity: row.capacity,
            tickets: row.tickets.0,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize, FromRow, TS)]
#[ts(export, rename = "NamedRef")]
pub struct Named {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AssignmentScope {
    Workspace,
    Products,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PersonAssignment {
    pub workspace: Named,
    pub scope: AssignmentScope,
    pub products: Vec<Named>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PersonRow {
    pub id: i64,
    pub email: String,
    pub role: String,
    pub workspaces: Vec<Named>,
    pub assignments: Vec<PersonAssignment>,
    pub locked: bool,
    pub github_login: String,
    pub oidc_linked: bool,
    pub oidc_subject: String,
}

#[derive(FromRow)]
struct AccountRecord {
    id: i64,
    email: String,
    role: String,
    github_login: Option<String>,
    oidc_subject: Option<String>,
    lock_until: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct MembershipRecord {
    account_id: i64,
    workspace_id: i64,
    workspace_name: String,
    scope: String,
    products: Json<Vec<Named>>,
}

fn assignment_of(row: &MembershipRecord) -> PersonAssignment {
    let whole = row.scope == "workspace";
    PersonAssignment {
        workspace: Named {
            id: row.workspace_id,
            name: row.workspace_name.clone(),
        },
        scope: if whole {
            AssignmentScope::Workspace
        } else {
            AssignmentScope::Products
        },
        products: if whole {
            Vec::new()
        } else {
            row.products.0.clone()
        },
    }
}

/// The people the viewer manages. An Admin sees everyone and every Workspace; anyone else the members of
/// `workspace` and only the Workspaces in `visible`. Without a Workspace a non-admin sees nobody.
pub async fn load_people(
    db: &PgPool,
    admin: bool,
    workspace: Option<i64>,
    visible: &[i64],
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<PersonRow>> {
    if !admin && workspace.is_none() {
        return Ok(Vec::new());
    }
    let accounts: Vec<AccountRecord> = sqlx::query_as(
        "SELECT a.id, a.email, a.role, a.github_login, a.oidc_subject, a.lock_until FROM accounts a \
         WHERE $1 OR EXISTS (SELECT 1 FROM memberships m WHERE m.account_id = a.id AND m.workspace_id = $2) \
         ORDER BY a.email, a.id",
    )
    .bind(admin)
    .bind(workspace)
    .fetch_all(db)
    .await?;
    let ids: Vec<i64> = accounts.iter().map(|account| account.id).collect();
    let memberships: Vec<MembershipRecord> = sqlx::query_as(
        "SELECT m.account_id, w.id AS workspace_id, w.name AS workspace_name, m.scope, \
           coalesce((SELECT jsonb_agg(jsonb_build_object('id', p.id, 'name', p.name) ORDER BY p.id) \
             FROM assignments x JOIN products p ON p.id = x.product_id \
             WHERE x.account_id = m.account_id AND x.workspace_id = m.workspace_id), '[]'::jsonb) AS products \
         FROM memberships m JOIN workspaces w ON w.id = m.workspace_id \
         WHERE m.account_id = ANY($1) AND ($2 OR w.id = ANY($3)) ORDER BY m.created_at, w.id",
    )
    .bind(&ids)
    .bind(admin)
    .bind(visible)
    .fetch_all(db)
    .await?;
    let mut by_account: BTreeMap<i64, Vec<MembershipRecord>> = BTreeMap::new();
    for row in memberships {
        by_account.entry(row.account_id).or_default().push(row);
    }
    Ok(accounts
        .into_iter()
        .map(|account| {
            let own = by_account.remove(&account.id).unwrap_or_default();
            PersonRow {
                id: account.id,
                locked: account.lock_until.is_some_and(|until| until > now),
                oidc_linked: account.oidc_subject.is_some(),
                oidc_subject: if admin {
                    account.oidc_subject.unwrap_or_default()
                } else {
                    String::new()
                },
                github_login: account.github_login.unwrap_or_default(),
                workspaces: own
                    .iter()
                    .map(|row| Named {
                        id: row.workspace_id,
                        name: row.workspace_name.clone(),
                    })
                    .collect(),
                assignments: if account.role == "product-owner" {
                    own.iter().map(assignment_of).collect()
                } else {
                    Vec::new()
                },
                email: account.email,
                role: account.role,
            }
        })
        .collect())
}
