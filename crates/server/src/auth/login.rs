use chrono::{DateTime, TimeDelta, Utc};
use sqlx::PgPool;

use super::limiter::LOGIN_FAILURES;
use super::password::{self, Verdict};
use super::{accounts, sessions};
use crate::api::extract::Account;
use crate::error::ApiError;
use crate::state::AppState;

pub const MAX_LOGIN_ATTEMPTS: i32 = 5;
pub const LOCK_TIME_MS: i64 = 600_000;
pub const WRONG_CREDENTIALS: &str = "The email or password provided is incorrect.";
pub const ACCOUNT_LOCKED: &str =
    "This user is locked due to having too many failed login attempts.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    /// Signed in; `token` is the value of the session cookie.
    In {
        account: Account,
        token: String,
    },
    Wrong,
    /// The account is locked after `MAX_LOGIN_ATTEMPTS` failures in a row, for `LOCK_TIME_MS`.
    Locked,
    /// The address has too many failed sign-ins in its window.
    Busy,
}

#[derive(sqlx::FromRow)]
struct Credentials {
    id: i64,
    password_hash: Option<String>,
    password_salt: Option<String>,
    lock_until: Option<DateTime<Utc>>,
}

/// Signs in with email and password. `ip` is the key of the per-address limit, `None` switches it off.
/// Only refused sign-ins count toward the limit.
pub async fn sign_in_with_password(
    state: &AppState,
    email: &str,
    password: &str,
    ip: Option<&str>,
) -> Result<SignIn, ApiError> {
    let now = state.clock.now();
    let max_failures = state.config.login_ip_max_attempts;
    if ip.is_some_and(|ip| LOGIN_FAILURES.blocked(ip, now, max_failures)) {
        return Ok(SignIn::Busy);
    }
    let outcome = check(&state.pool, email, password, now).await?;
    if let (Some(ip), SignIn::Wrong | SignIn::Locked) = (ip, &outcome) {
        LOGIN_FAILURES.failed(ip, now);
    }
    Ok(outcome)
}

async fn check(
    pool: &PgPool,
    email: &str,
    password: &str,
    now: DateTime<Utc>,
) -> Result<SignIn, ApiError> {
    let found: Option<Credentials> = sqlx::query_as(
        "SELECT id, password_hash, password_salt, lock_until FROM accounts WHERE email = $1",
    )
    .bind(email.trim().to_lowercase())
    .fetch_optional(pool)
    .await?;
    let Some(credentials) = found else {
        return Ok(SignIn::Wrong);
    };
    if accounts::is_locked(credentials.lock_until, now) {
        return Ok(SignIn::Locked);
    }
    let verdict = match credentials.password_hash.clone() {
        Some(hash) => {
            let (password, salt) = (password.to_owned(), credentials.password_salt.clone());
            blocking(move || password::verify(&password, &hash, salt.as_deref())).await?
        }
        None => Verdict::Wrong,
    };
    if verdict == Verdict::Wrong {
        count_failure(pool, credentials.id, now).await?;
        return Ok(SignIn::Wrong);
    }
    let passed: Option<Account> = sqlx::query_as(
        "UPDATE accounts SET login_attempts = 0, lock_until = NULL
         WHERE id = $1 AND (lock_until IS NULL OR lock_until <= $2)
         RETURNING id, email, role, github_login",
    )
    .bind(credentials.id)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some(account) = passed else {
        return Ok(SignIn::Locked);
    };
    if verdict == Verdict::RightButOld
        && let Err(error) = rehash(pool, &credentials, password).await
    {
        tracing::error!(%error, "failed to update the stored password hash");
    }
    let token = sessions::start(pool, account.id, now).await?;
    Ok(SignIn::In { account, token })
}

async fn count_failure(pool: &PgPool, id: i64, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE accounts SET
           login_attempts = CASE WHEN lock_until <= $2 THEN 1 ELSE login_attempts + 1 END,
           lock_until = CASE WHEN lock_until <= $2 THEN NULL
                             WHEN login_attempts + 1 >= $3 THEN $4
                             ELSE lock_until END
         WHERE id = $1",
    )
    .bind(id)
    .bind(now)
    .bind(MAX_LOGIN_ATTEMPTS)
    .bind(now + TimeDelta::milliseconds(LOCK_TIME_MS))
    .execute(pool)
    .await?;
    Ok(())
}

async fn rehash(pool: &PgPool, credentials: &Credentials, password: &str) -> Result<(), ApiError> {
    let password = password.to_owned();
    let hash = blocking(move || password::hash(&password)).await??;
    sqlx::query(
        "UPDATE accounts SET password_hash = $2, password_salt = NULL WHERE id = $1 AND password_hash = $3",
    )
    .bind(credentials.id)
    .bind(hash)
    .bind(&credentials.password_hash)
    .execute(pool)
    .await?;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApiError::Internal(Box::new(error)))
}
