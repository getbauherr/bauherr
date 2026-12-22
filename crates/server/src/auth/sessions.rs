use axum::http::{HeaderMap, HeaderValue};
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::{PgExecutor, PgPool};

use super::cookies::{self, SetCookie};
use super::{random_token, sha256_hex};
use crate::api::extract::Account;
use crate::config::Config;
use crate::error::ApiError;

pub const SESSION_COOKIE: &str = "bauherr-session";
pub const SESSION_TTL_S: i64 = 14 * 86400;

/// Starts a session and returns its token: the cookie value. Only the sha256 of the token is stored.
pub async fn start(pool: &PgPool, account_id: i64, now: DateTime<Utc>) -> Result<String, ApiError> {
    let token = random_token()?;
    sqlx::query("DELETE FROM sessions WHERE account_id = $1 AND expires_at <= $2")
        .bind(account_id)
        .bind(now)
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO sessions (token_hash, account_id, created_at, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(sha256_hex(&token))
    .bind(account_id)
    .bind(now)
    .bind(now + TimeDelta::seconds(SESSION_TTL_S))
    .execute(pool)
    .await?;
    Ok(token)
}

/// The account of a session that has not expired, unless the account is locked.
pub async fn resolve(
    db: impl PgExecutor<'_>,
    token: &str,
    now: DateTime<Utc>,
) -> Result<Option<Account>, sqlx::Error> {
    sqlx::query_as(
        "SELECT a.id, a.email, a.role, a.github_login
         FROM sessions s JOIN accounts a ON a.id = s.account_id
         WHERE s.token_hash = $1 AND s.expires_at > $2 AND (a.lock_until IS NULL OR a.lock_until <= $2)",
    )
    .bind(sha256_hex(token))
    .bind(now)
    .fetch_optional(db)
    .await
}

/// Signs the account out everywhere.
pub async fn end_all(db: impl PgExecutor<'_>, account_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE account_id = $1")
        .bind(account_id)
        .execute(db)
        .await?;
    Ok(())
}

pub fn token(headers: &HeaderMap) -> Option<&str> {
    cookies::read(headers, SESSION_COOKIE)
}

pub fn cookie(config: &Config, token: &str) -> Result<HeaderValue, ApiError> {
    session_cookie(config, token, SESSION_TTL_S)
}

pub fn cleared_cookie(config: &Config) -> Result<HeaderValue, ApiError> {
    session_cookie(config, "", 0)
}

fn session_cookie(config: &Config, value: &str, max_age: i64) -> Result<HeaderValue, ApiError> {
    let cookie = SetCookie {
        name: SESSION_COOKIE,
        value,
        path: "/",
        max_age,
        http_only: true,
    };
    cookies::set(config, &cookie)
}
