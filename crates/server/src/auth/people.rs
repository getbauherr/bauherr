use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgExecutor, PgPool};

use super::access::{Assignment, AssignmentRow};
use super::accounts::logins_of;
use super::email;
use crate::api::extract::{Account, Role};
use crate::db;
use crate::error::ApiError;

pub const ACCOUNT_CHANGED: &str =
    "This account changed while you were editing it. Reload and try again.";
pub const FORGE_LOGIN_TAKEN: &str = "This forge login is already linked to another account";
pub const ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS: &str = "Only a Product owner has assignments";
pub const ONE_ASSIGNMENT_PER_WORKSPACE: &str = "At most one assignment per Workspace";
pub const PRODUCTS_OF_ANOTHER_WORKSPACE: &str =
    "Products must belong to the Workspace of their assignment";
pub const ANOTHER_ADMIN_FIRST: &str = "Add another Admin first";
pub const EMAIL_TAKEN: &str = "A user with the given email is already registered.";
pub const VALUE_TAKEN: &str = "Value must be unique";
pub const EMAIL_INVALID: &str = "Please enter a valid email address.";

const ACCOUNT_LOCK_SPACE: i32 = 144;

pub struct NewAccount<'a> {
    pub email: &'a str,
    pub role: Role,
    /// From `password::hash`; `None` for an account that cannot sign in with a password.
    pub password_hash: Option<String>,
    /// Set when the account comes from an OIDC sign-in: such an account never becomes the first Admin.
    pub oidc_subject: Option<&'a str>,
    /// Memberships of a Bauherr or Admin; ignored for a Product owner.
    pub workspaces: &'a [i64],
    /// Only a Product owner has them.
    pub assignments: &'a [AssignmentRow],
}

/// What to change on an account; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct AccountChange {
    pub role: Option<Role>,
    /// Replaces the memberships of a Bauherr or Admin; ignored for a Product owner.
    pub workspaces: Option<Vec<i64>>,
    pub assignments: Option<Vec<AssignmentRow>>,
    pub github_login: Option<Option<String>>,
    pub oidc_subject: Option<Option<String>>,
    pub oidc_synced: Option<DateTime<Utc>>,
}

/// Creates an account. The first account becomes Admin unless it comes from OIDC.
pub async fn create(
    pool: &PgPool,
    new: &NewAccount<'_>,
    now: DateTime<Utc>,
) -> Result<Account, ApiError> {
    let email = new.email.trim().to_lowercase();
    if !email::valid(&email) {
        return Err(ApiError::Invalid(EMAIL_INVALID.to_owned()));
    }
    db::transaction(pool, async |conn: &mut PgConnection| {
        let first_local = new.oidc_subject.is_none()
            && sqlx::query_scalar::<_, bool>("SELECT NOT EXISTS (SELECT 1 FROM accounts)")
                .fetch_one(&mut *conn)
                .await?;
        let role = if first_local { Role::Admin } else { new.role };
        if role == Role::ProductOwner {
            check_assignments(conn, new.assignments).await?;
        } else if !new.assignments.is_empty() {
            return Err(ApiError::Invalid(
                ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS.to_owned(),
            ));
        }
        let account: Account = sqlx::query_as(
            "INSERT INTO accounts (email, role, password_hash, oidc_subject, oidc_synced, created_at, updated_at)
             VALUES ($1, $2, $3, $4, CASE WHEN $4::text IS NULL THEN NULL ELSE $5::timestamptz END, $5, $5)
             RETURNING id, email, role, github_login",
        )
        .bind(&email)
        .bind(role.as_str())
        .bind(&new.password_hash)
        .bind(new.oidc_subject)
        .bind(now)
        .fetch_one(&mut *conn)
        .await
        .map_err(taken)?;
        if role == Role::ProductOwner {
            store_assignments(conn, account.id, new.assignments).await?;
        } else {
            store_workspaces(conn, account.id, new.workspaces).await?;
        }
        Ok(account)
    })
    .await
}

/// Changes an account and keeps its invariants: one forge login belongs to one account, only a Product
/// owner has assignments, a Product owner has a membership exactly where they have an assignment and holds
/// no API key. Of two writers that race, the second is refused with `ACCOUNT_CHANGED`.
pub async fn update(
    pool: &PgPool,
    id: i64,
    change: &AccountChange,
    now: DateTime<Utc>,
) -> Result<Account, ApiError> {
    db::transaction(pool, async |conn: &mut PgConnection| {
        let read: Option<(String, Option<String>, DateTime<Utc>)> =
            sqlx::query_as("SELECT role, github_login, updated_at FROM accounts WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *conn)
                .await?;
        let Some((stored_role, stored_login, read_at)) = read else {
            return Err(ApiError::NotFound);
        };
        let stored_role = Role::try_from(stored_role)?;
        sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2::text))")
            .bind(ACCOUNT_LOCK_SPACE)
            .bind(id)
            .execute(&mut *conn)
            .await?;
        let changed_at: DateTime<Utc> =
            sqlx::query_scalar("SELECT updated_at FROM accounts WHERE id = $1")
                .bind(id)
                .fetch_one(&mut *conn)
                .await?;
        if changed_at != read_at {
            return Err(ApiError::Stale(ACCOUNT_CHANGED.to_owned()));
        }
        if let Some(Some(login)) = &change.github_login
            && !login.is_empty()
            && Some(login) != stored_login.as_ref()
        {
            check_forge_login_free(conn, login, id).await?;
        }
        let role = change.role.unwrap_or(stored_role);
        if role == Role::ProductOwner {
            match &change.assignments {
                Some(rows) => {
                    check_assignments(conn, rows).await?;
                    store_assignments(conn, id, rows).await?;
                }
                None if stored_role != Role::ProductOwner => {
                    store_assignments(conn, id, &[]).await?;
                }
                None => {}
            }
        } else {
            if change.role.is_some() && stored_role == Role::ProductOwner {
                widen_memberships(conn, id).await?;
            } else if change
                .assignments
                .as_ref()
                .is_some_and(|rows| !rows.is_empty())
            {
                return Err(ApiError::Invalid(
                    ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS.to_owned(),
                ));
            }
            if let Some(workspaces) = &change.workspaces {
                sqlx::query("DELETE FROM memberships WHERE account_id = $1")
                    .bind(id)
                    .execute(&mut *conn)
                    .await?;
                store_workspaces(conn, id, workspaces).await?;
            }
        }
        sqlx::query_as(
            "UPDATE accounts SET
               role = $2,
               github_login = CASE WHEN $3 THEN $4 ELSE github_login END,
               oidc_subject = CASE WHEN $5 THEN $6 ELSE oidc_subject END,
               oidc_synced = COALESCE($7, oidc_synced),
               api_key_hash = CASE WHEN $2 = 'product-owner' THEN NULL ELSE api_key_hash END,
               updated_at = greatest($8, updated_at + interval '1 millisecond')
             WHERE id = $1
             RETURNING id, email, role, github_login",
        )
        .bind(id)
        .bind(role.as_str())
        .bind(change.github_login.is_some())
        .bind(change.github_login.as_ref().and_then(Option::as_deref))
        .bind(change.oidc_subject.is_some())
        .bind(change.oidc_subject.as_ref().and_then(Option::as_deref))
        .bind(change.oidc_synced)
        .bind(now)
        .fetch_one(&mut *conn)
        .await
        .map_err(taken)
    })
    .await
}

/// Refuses with `ANOTHER_ADMIN_FIRST` when `id` is the only Admin.
pub async fn assert_another_admin(db: impl PgExecutor<'_>, id: i64) -> Result<(), ApiError> {
    let another: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE role = 'admin' AND id <> $1)",
    )
    .bind(id)
    .fetch_one(db)
    .await?;
    if another {
        Ok(())
    } else {
        Err(ApiError::Invalid(ANOTHER_ADMIN_FIRST.to_owned()))
    }
}

/// Ends the lock after failed sign-ins and forgets the failures.
pub async fn unlock(
    db: impl PgExecutor<'_>,
    id: i64,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE accounts SET lock_until = NULL, login_attempts = 0,
                updated_at = greatest($2, updated_at + interval '1 millisecond')
         WHERE id = $1",
    )
    .bind(id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

fn taken(error: sqlx::Error) -> ApiError {
    let constraint = error
        .as_database_error()
        .filter(|error| error.is_unique_violation())
        .and_then(|error| error.constraint());
    match constraint {
        Some("accounts_email_key") => ApiError::Invalid(EMAIL_TAKEN.to_owned()),
        Some("accounts_oidc_subject_key") => ApiError::Invalid(VALUE_TAKEN.to_owned()),
        _ => error.into(),
    }
}

async fn check_forge_login_free(
    conn: &mut PgConnection,
    login: &str,
    id: i64,
) -> Result<(), ApiError> {
    let mine = logins_of(Some(login));
    let others: Vec<String> = sqlx::query_scalar(
        "SELECT github_login FROM accounts WHERE github_login IS NOT NULL AND id <> $1",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    let taken = others
        .iter()
        .flat_map(|other| logins_of(Some(other)))
        .any(|other| mine.contains(&other));
    if taken {
        Err(ApiError::Invalid(FORGE_LOGIN_TAKEN.to_owned()))
    } else {
        Ok(())
    }
}

async fn check_assignments(
    conn: &mut PgConnection,
    rows: &[AssignmentRow],
) -> Result<(), ApiError> {
    let workspaces: HashSet<i64> = rows.iter().map(|row| row.workspace_id).collect();
    if workspaces.len() != rows.len() {
        return Err(ApiError::Invalid(ONE_ASSIGNMENT_PER_WORKSPACE.to_owned()));
    }
    for row in rows {
        let Assignment::Products(products) = &row.reach else {
            continue;
        };
        let wanted: HashSet<i64> = products.iter().copied().collect();
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM products WHERE id = ANY($1) AND workspace_id = $2",
        )
        .bind(products)
        .bind(row.workspace_id)
        .fetch_one(&mut *conn)
        .await?;
        if usize::try_from(found).ok() != Some(wanted.len()) {
            return Err(ApiError::Invalid(PRODUCTS_OF_ANOTHER_WORKSPACE.to_owned()));
        }
    }
    Ok(())
}

async fn store_assignments(
    conn: &mut PgConnection,
    account_id: i64,
    rows: &[AssignmentRow],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM memberships WHERE account_id = $1")
        .bind(account_id)
        .execute(&mut *conn)
        .await?;
    for row in rows {
        let (scope, products): (&str, &[i64]) = match &row.reach {
            Assignment::Workspace => ("workspace", &[]),
            Assignment::Products(products) => ("products", products),
        };
        sqlx::query(
            "INSERT INTO memberships (account_id, workspace_id, scope) VALUES ($1, $2, $3)",
        )
        .bind(account_id)
        .bind(row.workspace_id)
        .bind(scope)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "INSERT INTO assignments (account_id, workspace_id, product_id)
             SELECT DISTINCT $1::bigint, $2::bigint, product FROM unnest($3::bigint[]) AS product",
        )
        .bind(account_id)
        .bind(row.workspace_id)
        .bind(products)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn store_workspaces(
    conn: &mut PgConnection,
    account_id: i64,
    workspaces: &[i64],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO memberships (account_id, workspace_id, scope)
         SELECT DISTINCT $1::bigint, workspace, 'workspace' FROM unnest($2::bigint[]) AS workspace",
    )
    .bind(account_id)
    .bind(workspaces)
    .execute(conn)
    .await?;
    Ok(())
}

async fn widen_memberships(conn: &mut PgConnection, account_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM assignments WHERE account_id = $1")
        .bind(account_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE memberships SET scope = 'workspace' WHERE account_id = $1")
        .bind(account_id)
        .execute(conn)
        .await?;
    Ok(())
}
