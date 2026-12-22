use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, PgPool};

use super::{access, random_token, sha256_hex};
use crate::api::extract::{Account, AgentKey, Role};
use crate::error::ApiError;

pub const AGENT_KEY_PREFIX: &str = "bha_";
pub const WORKSPACE_DELETED: &str = "That Workspace is deleted: restore it first.";
pub const NOT_A_MEMBER: &str = "You are not a member of that Workspace.";
pub const NO_SUCH_AGENT_KEY: &str = "No such agent key.";
pub const NO_KEY_FOR_PRODUCT_OWNER: &str = "A Product owner cannot have an API key";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AgentKeyRow {
    pub id: i64,
    pub label: String,
    /// The first 8 characters of the key, to recognise it in lists.
    pub prefix: String,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// Creates an agent key for `workspace_id` and returns it: `bha_` and 64 hex characters, shown once.
pub async fn mint_agent_key(
    pool: &PgPool,
    owner: &Account,
    label: &str,
    workspace_id: i64,
    now: DateTime<Utc>,
) -> Result<String, ApiError> {
    if access::is_archived(pool, workspace_id).await? {
        return Err(ApiError::Invalid(WORKSPACE_DELETED.to_owned()));
    }
    if !access::may_work_in(pool, owner, workspace_id).await? {
        return Err(ApiError::Invalid(NOT_A_MEMBER.to_owned()));
    }
    let token = format!("{AGENT_KEY_PREFIX}{}", random_token()?);
    let label = Some(label.trim())
        .filter(|label| !label.is_empty())
        .unwrap_or("agent");
    sqlx::query(
        "INSERT INTO agent_keys (owner_id, workspace_id, label, key_hash, prefix, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $6)",
    )
    .bind(owner.id)
    .bind(workspace_id)
    .bind(label)
    .bind(sha256_hex(&token))
    .bind(&token[..8])
    .bind(now)
    .execute(pool)
    .await?;
    Ok(token)
}

/// Revokes a key of `owner_id`. A revoked key stays listed.
pub async fn revoke_agent_key(
    db: impl PgExecutor<'_>,
    owner_id: i64,
    key_id: i64,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let revoked = sqlx::query(
        "UPDATE agent_keys SET revoked_at = $3, updated_at = $3 WHERE id = $1 AND owner_id = $2",
    )
    .bind(key_id)
    .bind(owner_id)
    .bind(now)
    .execute(db)
    .await?;
    if revoked.rows_affected() == 0 {
        return Err(ApiError::Invalid(NO_SUCH_AGENT_KEY.to_owned()));
    }
    Ok(())
}

/// The keys `owner_id` holds for a Workspace, newest first.
pub async fn list_agent_keys(
    db: impl PgExecutor<'_>,
    owner_id: i64,
    workspace_id: i64,
) -> Result<Vec<AgentKeyRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, label, prefix, last_used_at, revoked_at FROM agent_keys
         WHERE owner_id = $1 AND workspace_id = $2
         ORDER BY created_at DESC, id DESC",
    )
    .bind(owner_id)
    .bind(workspace_id)
    .fetch_all(db)
    .await
}

#[derive(sqlx::FromRow)]
struct ResolvedKey {
    key_id: i64,
    workspace_id: i64,
    #[sqlx(flatten)]
    owner: Account,
}

/// The key and its owner for a bearer token, and notes the use. `None` for an unknown or revoked key and
/// for a locked owner.
pub async fn resolve_agent_key(
    db: impl PgExecutor<'_>,
    token: &str,
    now: DateTime<Utc>,
) -> Result<Option<AgentKey>, sqlx::Error> {
    let resolved: Option<ResolvedKey> = sqlx::query_as(
        "UPDATE agent_keys k SET last_used_at = $2, updated_at = $2
         FROM accounts a
         WHERE k.key_hash = $1 AND k.revoked_at IS NULL AND a.id = k.owner_id
           AND (a.lock_until IS NULL OR a.lock_until <= $2)
         RETURNING k.id AS key_id, k.workspace_id, a.id, a.email, a.role, a.github_login",
    )
    .bind(sha256_hex(token))
    .bind(now)
    .fetch_optional(db)
    .await?;
    Ok(resolved.map(|key| AgentKey {
        key_id: key.key_id,
        workspace_id: key.workspace_id,
        owner: key.owner,
    }))
}

pub async fn has_api_key(db: impl PgExecutor<'_>, account_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = $1 AND api_key_hash IS NOT NULL)",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

/// Replaces the personal API key of the account and returns the new one: 64 hex characters, shown once.
pub async fn rotate_api_key(
    db: impl PgExecutor<'_>,
    account_id: i64,
    now: DateTime<Utc>,
) -> Result<String, ApiError> {
    let key = random_token()?;
    let rotated = sqlx::query(
        "UPDATE accounts SET api_key_hash = $2, updated_at = greatest($3, updated_at + interval '1 millisecond')
         WHERE id = $1 AND role <> 'product-owner'",
    )
    .bind(account_id)
    .bind(sha256_hex(&key))
    .bind(now)
    .execute(db)
    .await?;
    if rotated.rows_affected() == 0 {
        return Err(ApiError::Invalid(NO_KEY_FOR_PRODUCT_OWNER.to_owned()));
    }
    Ok(key)
}

pub async fn revoke_api_key(
    db: impl PgExecutor<'_>,
    account_id: i64,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE accounts SET api_key_hash = NULL, updated_at = greatest($2, updated_at + interval '1 millisecond')
         WHERE id = $1",
    )
    .bind(account_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The holder of a personal API key with the Workspaces of their memberships. `None` for an unknown key and
/// for a locked account.
pub async fn resolve_api_key(
    pool: &PgPool,
    key: &str,
    now: DateTime<Utc>,
) -> Result<Option<(Account, Vec<i64>)>, sqlx::Error> {
    let found: Option<Account> = sqlx::query_as(
        "SELECT id, email, role, github_login FROM accounts
         WHERE api_key_hash = $1 AND (lock_until IS NULL OR lock_until <= $2)",
    )
    .bind(sha256_hex(key))
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some(account) = found else {
        return Ok(None);
    };
    let workspaces = sqlx::query_scalar(
        "SELECT workspace_id FROM memberships WHERE account_id = $1 ORDER BY created_at, workspace_id",
    )
    .bind(account.id)
    .fetch_all(pool)
    .await?;
    Ok(Some((account, workspaces)))
}

/// Whether the owner of an agent key may still use it: a Bauherr or Admin who works in the key's
/// Workspace, which is not archived.
pub async fn may_use(pool: &PgPool, key: &AgentKey) -> Result<bool, sqlx::Error> {
    Ok(matches!(key.owner.role, Role::Admin | Role::Bauherr)
        && access::may_work_in(pool, &key.owner, key.workspace_id).await?
        && !access::is_archived(pool, key.workspace_id).await?)
}
