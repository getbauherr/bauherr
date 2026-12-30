use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

use super::claims::{Claims, resync_role, role_required, sync_from};
use crate::api::extract::{Account, Role};
use crate::auth::people::{self, AccountChange, NewAccount};
use crate::auth::{accounts, sessions};
use crate::config::OidcConfig;
use crate::error::ApiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OidcSignIn {
    In(Account),
    /// The `error` code of the login page: `oidc-link` or `oidc-role`.
    Refused(&'static str),
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => "undefined".to_owned(),
    }
}

async fn workspace_ids(pool: &PgPool, slugs: &[String]) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM workspaces WHERE slug = ANY($1) ORDER BY id")
        .bind(slugs)
        .fetch_all(pool)
        .await
}

/// Finds or creates the account of verified claims and syncs role and Workspaces from them. An account is
/// matched by `<iss>|<sub>` only: an email that already has an account without that subject is refused, never
/// linked.
pub async fn sign_in_account(
    pool: &PgPool,
    oidc: &OidcConfig,
    claims: &Claims,
    now: DateTime<Utc>,
) -> Result<OidcSignIn, ApiError> {
    let email = text(claims.get("email")).to_lowercase();
    let subject = format!("{}|{}", text(claims.get("iss")), text(claims.get("sub")));
    let by_subject = accounts::find_by_oidc_subject(pool, &subject).await?;
    if by_subject.is_none() && accounts::find_by_email(pool, &email).await?.is_some() {
        return Ok(OidcSignIn::Refused("oidc-link"));
    }
    let sync = sync_from(claims, oidc);
    if role_required(oidc) && sync.role.is_none() {
        if let Some(account) = &by_subject {
            sessions::end_all(pool, account.id).await?;
        }
        tracing::warn!("oidc_login_refused");
        return Ok(OidcSignIn::Refused("oidc-role"));
    }
    let workspaces = match &sync.slugs {
        Some(slugs) => Some(workspace_ids(pool, slugs).await?),
        None => None,
    };
    let account = if let Some(account) = by_subject {
        let change = AccountChange {
            role: sync.role.map(|role| resync_role(Some(account.role), role)),
            workspaces,
            oidc_subject: Some(Some(subject)),
            oidc_synced: Some(now),
            ..AccountChange::default()
        };
        people::update(pool, account.id, &change, now).await?
    } else {
        let new = NewAccount {
            email: &email,
            role: sync.role.unwrap_or(Role::Bauherr),
            password_hash: None,
            oidc_subject: Some(&subject),
            workspaces: workspaces.as_deref().unwrap_or_default(),
            assignments: &[],
        };
        people::create(pool, &new, now).await?
    };
    Ok(OidcSignIn::In(account))
}
