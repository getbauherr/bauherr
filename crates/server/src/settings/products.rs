use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::guards::{
    NOT_IN_WORKSPACE, Owned, assert_in_workspace, assert_no_tickets, blocked_by_product,
};
use super::path_sets::{PathSets, parse_path_sets};
use super::workspaces::slug_of;
use super::{Error, Result, Services, unique_violation};
use crate::auth::hex;
use crate::db;
use crate::secrets::seal;

pub const OTHER_REPO: &str = "__other";

macro_rules! product_columns {
    () => {
        "id, workspace_id, name, slug, state, connected_at, executor, release_mode,
    staging_url, deploy_checks, deploy_wait_minutes, required_checks, risk_areas, path_sets,
    intake_excluded_labels, outside_issues_per_day, reporter_remind_days, reporter_silent_days,
    backlog_brief_limit, auto_close, auto_accept, auto_accept_max_send_back, incident_intake,
    incident_secret IS NOT NULL AS has_incident_secret, created_at, updated_at"
    };
}
pub(crate) use product_columns;

/// A Product row. The incident secret is never part of it.
#[derive(Debug, Clone, FromRow)]
pub struct Product {
    pub id: i64,
    pub workspace_id: i64,
    pub name: String,
    pub slug: String,
    pub state: String,
    pub connected_at: Option<DateTime<Utc>>,
    pub executor: String,
    pub release_mode: String,
    pub staging_url: Option<String>,
    pub deploy_checks: Option<String>,
    pub deploy_wait_minutes: i32,
    pub required_checks: Option<String>,
    pub risk_areas: Json<Vec<String>>,
    pub path_sets: Json<PathSets>,
    pub intake_excluded_labels: Json<Vec<String>>,
    pub outside_issues_per_day: i32,
    pub reporter_remind_days: i32,
    pub reporter_silent_days: i32,
    pub backlog_brief_limit: i32,
    pub auto_close: bool,
    pub auto_accept: bool,
    pub auto_accept_max_send_back: i32,
    pub incident_intake: bool,
    pub has_incident_secret: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A Product of `workspace`, or `None` when there is none with that id in it.
pub async fn find(db: impl PgExecutor<'_>, workspace: i64, id: i64) -> Result<Option<Product>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        product_columns!(),
        " FROM products WHERE id = $1 AND workspace_id = $2"
    ))
    .bind(id)
    .bind(workspace)
    .fetch_optional(db)
    .await?)
}

/// The fields of a Product settings form; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct ProductChange {
    pub state: Option<String>,
    pub executor: Option<String>,
    pub release_mode: Option<String>,
    pub staging_url: Option<String>,
    pub deploy_checks: Option<String>,
    pub required_checks: Option<String>,
    pub deploy_wait_minutes: Option<i32>,
    pub risk_areas: Option<Vec<String>>,
    pub path_sets: Option<PathSets>,
    pub intake_excluded_labels: Option<Vec<String>>,
    pub outside_issues_per_day: Option<i32>,
    pub reporter_remind_days: Option<i32>,
    pub reporter_silent_days: Option<i32>,
    pub backlog_brief_limit: Option<i32>,
    pub auto_close: Option<bool>,
    pub auto_accept: Option<bool>,
    pub auto_accept_max_send_back: Option<i32>,
    pub incident_intake: Option<bool>,
}

/// Applies `change` to a Product of `workspace`; refuses with `Not in this Workspace` for any other.
pub async fn update(
    db: impl PgExecutor<'_>,
    workspace: i64,
    id: i64,
    change: &ProductChange,
    now: DateTime<Utc>,
) -> Result<()> {
    let updated = sqlx::query(
        "UPDATE products SET
           state = COALESCE($3, state), executor = COALESCE($4, executor),
           release_mode = COALESCE($5, release_mode), staging_url = COALESCE($6, staging_url),
           deploy_checks = COALESCE($7, deploy_checks), required_checks = COALESCE($8, required_checks),
           deploy_wait_minutes = COALESCE($9, deploy_wait_minutes), risk_areas = COALESCE($10, risk_areas),
           path_sets = COALESCE($11, path_sets), intake_excluded_labels = COALESCE($12, intake_excluded_labels),
           outside_issues_per_day = COALESCE($13, outside_issues_per_day),
           reporter_remind_days = COALESCE($14, reporter_remind_days),
           reporter_silent_days = COALESCE($15, reporter_silent_days),
           backlog_brief_limit = COALESCE($16, backlog_brief_limit), auto_close = COALESCE($17, auto_close),
           auto_accept = COALESCE($18, auto_accept),
           auto_accept_max_send_back = COALESCE($19, auto_accept_max_send_back),
           incident_intake = COALESCE($20, incident_intake), updated_at = $21
         WHERE id = $1 AND workspace_id = $2",
    )
    .bind(id)
    .bind(workspace)
    .bind(&change.state)
    .bind(&change.executor)
    .bind(&change.release_mode)
    .bind(&change.staging_url)
    .bind(&change.deploy_checks)
    .bind(&change.required_checks)
    .bind(change.deploy_wait_minutes)
    .bind(change.risk_areas.as_ref().map(Json))
    .bind(change.path_sets.as_ref().map(Json))
    .bind(change.intake_excluded_labels.as_ref().map(Json))
    .bind(change.outside_issues_per_day)
    .bind(change.reporter_remind_days)
    .bind(change.reporter_silent_days)
    .bind(change.backlog_brief_limit)
    .bind(change.auto_close)
    .bind(change.auto_accept)
    .bind(change.auto_accept_max_send_back)
    .bind(change.incident_intake)
    .bind(now)
    .execute(db)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::refused(NOT_IN_WORKSPACE));
    }
    Ok(())
}

/// Saves the path sets form; a line that does not parse is an error on the field `sets`.
pub async fn save_path_sets(
    db: impl PgExecutor<'_>,
    workspace: i64,
    id: i64,
    text: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let sets = parse_path_sets(text).map_err(|sentence| Error::field("sets", &sentence))?;
    let change = ProductChange {
        path_sets: Some(sets),
        ..ProductChange::default()
    };
    update(db, workspace, id, &change, now).await
}

/// Switches a Product between `observing` and `active`. `true` when it just became active: the caller
/// then sends what was held back.
pub async fn set_state(
    db: &mut PgConnection,
    workspace: i64,
    id: i64,
    state: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    if !["observing", "active"].contains(&state) {
        return Err(Error::refused("Choose observing or active."));
    }
    let before = find(&mut *db, workspace, id)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    let change = ProductChange {
        state: Some(state.to_owned()),
        ..ProductChange::default()
    };
    update(&mut *db, workspace, id, &change, now).await?;
    Ok(before.state != "active" && state == "active")
}

/// The names of the checks the forge requires, over every ticket source of the Product.
pub async fn forge_check_names(
    db: impl PgExecutor<'_>,
    workspace: i64,
    id: i64,
) -> Result<Vec<String>> {
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT name FROM ticket_sources s,
           LATERAL jsonb_array_elements_text(COALESCE(s.required_check_names, '[]')) AS name
         WHERE s.product_id = $1 AND s.workspace_id = $2 ORDER BY name",
    )
    .bind(id)
    .bind(workspace)
    .fetch_all(db)
    .await?;
    Ok(names)
}

/// Takes the checks the forge requires as the Product's required checks, once and only while it has none.
pub async fn copy_forge_checks(
    db: &mut PgConnection,
    workspace: i64,
    id: i64,
    now: DateTime<Utc>,
) -> Result<()> {
    let product = find(&mut *db, workspace, id)
        .await?
        .ok_or_else(|| Error::refused(NOT_IN_WORKSPACE))?;
    if !product
        .required_checks
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        return Err(Error::refused("Required checks are already set."));
    }
    let names = forge_check_names(&mut *db, workspace, id).await?;
    if names.is_empty() {
        return Err(Error::refused("The forge does not require any checks."));
    }
    let change = ProductChange {
        required_checks: Some(names.join(", ")),
        ..ProductChange::default()
    };
    update(&mut *db, workspace, id, &change, now).await
}

/// Makes a new incident secret, stores it sealed and returns it: it is shown once.
pub async fn create_incident_secret(sv: &Services<'_>, workspace: i64, id: i64) -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    let secret = hex(&bytes);
    let updated = sqlx::query(
        "UPDATE products SET incident_secret = $3, updated_at = $4 WHERE id = $1 AND workspace_id = $2",
    )
    .bind(id)
    .bind(workspace)
    .bind(seal(sv.keys, &secret)?)
    .bind(sv.now)
    .execute(sv.pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::refused(NOT_IN_WORKSPACE));
    }
    Ok(secret)
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_repository(name: &str) -> bool {
    let segment = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    };
    let parts: Vec<&str> = name.split('/').collect();
    parts.len() >= 2 && parts.into_iter().all(segment)
}

/// The form of a new Product with its first repository.
#[derive(Debug, Clone, Default)]
pub struct NewProduct {
    pub name: String,
    pub slug: String,
    pub connection: Option<i64>,
    /// `OTHER_REPO` reads `repo_other` instead.
    pub full_name: String,
    pub repo_other: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Created {
    pub product: i64,
}

async fn add_repository_rows(
    conn: &mut PgConnection,
    workspace: i64,
    product: i64,
    connection: Option<i64>,
    full_name: &str,
    read_tickets: bool,
    now: DateTime<Utc>,
) -> Result<()> {
    if full_name.is_empty() {
        return Err(Error::field("fullName", "This field is required."));
    }
    if let Some(connection) = connection {
        assert_in_workspace(&mut *conn, Owned::Connections, &[connection], workspace).await?;
    }
    sqlx::query(
        "INSERT INTO repositories (workspace_id, product_id, full_name, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $4)",
    )
    .bind(workspace)
    .bind(product)
    .bind(full_name)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if !read_tickets {
        return Ok(());
    }
    let connection =
        connection.ok_or_else(|| Error::field("connection", "This field is required."))?;
    sqlx::query(
        "INSERT INTO ticket_sources (workspace_id, product_id, connection_id, repo, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $5)",
    )
    .bind(workspace)
    .bind(product)
    .bind(connection)
    .bind(full_name)
    .bind(now)
    .execute(&mut *conn)
    .await
    .map_err(|error| {
        if unique_violation(&error, "ticket_sources_connection_id_repo_key") {
            Error::field("fullName", "Value must be unique")
        } else {
            error.into()
        }
    })?;
    sqlx::query(
        "UPDATE products SET connected_at = $2, updated_at = $2 WHERE id = $1 AND connected_at IS NULL",
    )
    .bind(product)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Creates a Product, its first repository and the ticket source that reads the repository, all or
/// nothing.
pub async fn create_with_repository(
    sv: &Services<'_>,
    workspace: i64,
    form: &NewProduct,
) -> Result<Created> {
    let name = form.name.trim();
    let slug = if form.slug.trim().is_empty() {
        slug_of(name)
    } else {
        form.slug.trim().to_owned()
    };
    let full_name = if form.full_name == OTHER_REPO {
        form.repo_other.trim()
    } else {
        form.full_name.trim()
    };
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM products WHERE slug = $1 AND workspace_id = $2)",
        )
        .bind(&slug)
        .bind(workspace)
        .fetch_one(&mut *conn)
        .await?;
        if taken {
            return Err(Error::field(
                "slug",
                "Another Product already uses this short name.",
            ));
        }
        if full_name.is_empty() {
            return Err(Error::field("fullName", "Choose a repository."));
        }
        if !valid_repository(full_name) {
            return Err(Error::field(
                "fullName",
                "Use owner/name, for example acme/shop.",
            ));
        }
        if !valid_slug(&slug) {
            return Err(Error::field(
                "slug",
                "Use lowercase letters, digits and dashes.",
            ));
        }
        if name.is_empty() {
            return Err(Error::field("name", "This field is required."));
        }
        let product: i64 = sqlx::query_scalar(
            "INSERT INTO products (workspace_id, name, slug, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $4) RETURNING id",
        )
        .bind(workspace)
        .bind(name)
        .bind(&slug)
        .bind(sv.now)
        .fetch_one(&mut *conn)
        .await?;
        add_repository_rows(
            conn,
            workspace,
            product,
            form.connection,
            full_name,
            true,
            sv.now,
        )
        .await?;
        Ok(Created { product })
    })
    .await
}

/// Adds a repository to a Product, with a ticket source when `read_tickets`. `true` when it is the
/// first ticket source of the Product: the caller sends the owner to the connect page.
pub async fn add_repository(
    sv: &Services<'_>,
    workspace: i64,
    product: i64,
    connection: Option<i64>,
    full_name: &str,
    read_tickets: bool,
) -> Result<bool> {
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        assert_in_workspace(&mut *conn, Owned::Products, &[product], workspace).await?;
        let first: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM ticket_sources WHERE product_id = $1)",
        )
        .bind(product)
        .fetch_one(&mut *conn)
        .await?;
        add_repository_rows(
            conn,
            workspace,
            product,
            connection,
            full_name.trim(),
            read_tickets,
            sv.now,
        )
        .await?;
        Ok(first && read_tickets)
    })
    .await
}

/// Deletes a Product that nothing points at and that has no tickets. Its assignments, mirror rows,
/// notes and releases go with it.
pub async fn delete(db: &mut PgConnection, workspace: i64, id: i64) -> Result<()> {
    assert_in_workspace(&mut *db, Owned::Products, &[id], workspace).await?;
    let blocked = blocked_by_product(&mut *db, id).await?;
    if !blocked.is_empty() {
        return Err(Error::refused(format!("Still referenced by {blocked}.")));
    }
    assert_no_tickets(&mut *db, id).await?;
    sqlx::query("DELETE FROM products WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
