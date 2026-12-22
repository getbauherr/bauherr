use chrono::{DateTime, Utc};
use sqlx::PgExecutor;

use crate::api::extract::Account;

pub async fn find(db: impl PgExecutor<'_>, id: i64) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as("SELECT id, email, role, github_login FROM accounts WHERE id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Emails are stored in lower case; `email` may come in any case.
pub async fn find_by_email(
    db: impl PgExecutor<'_>,
    email: &str,
) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as("SELECT id, email, role, github_login FROM accounts WHERE email = $1")
        .bind(email.trim().to_lowercase())
        .fetch_optional(db)
        .await
}

/// `subject` is `<issuer>|<sub>`.
pub async fn find_by_oidc_subject(
    db: impl PgExecutor<'_>,
    subject: &str,
) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as("SELECT id, email, role, github_login FROM accounts WHERE oidc_subject = $1")
        .bind(subject)
        .fetch_optional(db)
        .await
}

/// The account one of whose forge logins is `login`, case ignored.
pub async fn find_by_forge_login(
    db: impl PgExecutor<'_>,
    login: &str,
) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, email, role, github_login FROM accounts
         WHERE lower(trim($1)) <> ''
           AND lower(trim($1)) IN (SELECT trim(entry) FROM unnest(string_to_array(lower(github_login), ',')) AS entry)
         ORDER BY id LIMIT 1",
    )
    .bind(login)
    .fetch_optional(db)
    .await
}

/// The forge logins of an account: its `github_login` split at commas, trimmed, in lower case.
pub fn logins_of(github_login: Option<&str>) -> Vec<String> {
    github_login
        .unwrap_or_default()
        .split(',')
        .map(|login| login.trim().to_lowercase())
        .filter(|login| !login.is_empty())
        .collect()
}

pub fn is_locked(lock_until: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    lock_until.is_some_and(|until| until > now)
}
