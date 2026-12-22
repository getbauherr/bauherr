use sqlx::PgExecutor;

use crate::api::extract::{Account, Role, WorkspaceRef};

/// What a Product owner reaches in one Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assignment {
    /// Every Product of the Workspace.
    Workspace,
    /// The listed Products; an empty list grants nothing.
    Products(Vec<i64>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentRow {
    pub workspace_id: i64,
    pub reach: Assignment,
}

#[derive(sqlx::FromRow)]
struct MembershipRow {
    workspace_id: i64,
    scope: String,
    products: Vec<i64>,
}

impl From<MembershipRow> for AssignmentRow {
    fn from(row: MembershipRow) -> Self {
        Self {
            workspace_id: row.workspace_id,
            reach: if row.scope == "workspace" {
                Assignment::Workspace
            } else {
                Assignment::Products(row.products)
            },
        }
    }
}

async fn memberships(
    db: impl PgExecutor<'_>,
    account_id: i64,
    workspace_id: Option<i64>,
) -> Result<Vec<AssignmentRow>, sqlx::Error> {
    let rows: Vec<MembershipRow> = sqlx::query_as(
        "SELECT m.workspace_id, m.scope,
                COALESCE(array_agg(a.product_id ORDER BY a.product_id) FILTER (WHERE a.product_id IS NOT NULL),
                         '{}') AS products
         FROM memberships m
         LEFT JOIN assignments a ON a.account_id = m.account_id AND a.workspace_id = m.workspace_id
         WHERE m.account_id = $1 AND ($2::bigint IS NULL OR m.workspace_id = $2)
         GROUP BY m.workspace_id, m.scope, m.created_at
         ORDER BY m.created_at, m.workspace_id",
    )
    .bind(account_id)
    .bind(workspace_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(AssignmentRow::from).collect())
}

/// The assignments of a Product owner, one per Workspace.
pub async fn assignments(
    db: impl PgExecutor<'_>,
    account_id: i64,
) -> Result<Vec<AssignmentRow>, sqlx::Error> {
    memberships(db, account_id, None).await
}

/// `None` for anyone but a Product owner, and for a Workspace without an assignment.
pub async fn assignment_of(
    db: impl PgExecutor<'_>,
    account: &Account,
    workspace_id: i64,
) -> Result<Option<Assignment>, sqlx::Error> {
    if account.role != Role::ProductOwner {
        return Ok(None);
    }
    let rows = memberships(db, account.id, Some(workspace_id)).await?;
    Ok(rows.into_iter().next().map(|row| row.reach))
}

/// An Admin works in every Workspace, anyone else in the Workspaces of their memberships.
pub async fn may_work_in(
    db: impl PgExecutor<'_>,
    account: &Account,
    workspace_id: i64,
) -> Result<bool, sqlx::Error> {
    if account.role == Role::Admin {
        return Ok(true);
    }
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM memberships WHERE account_id = $1 AND workspace_id = $2)",
    )
    .bind(account.id)
    .bind(workspace_id)
    .fetch_one(db)
    .await
}

/// Whether the account may open a request of `product_id` in `workspace_id`. A Product owner needs an
/// assignment that covers the Product; anyone else has to be a Bauherr who works in the Workspace.
pub async fn may_open_request(
    db: impl PgExecutor<'_>,
    account: &Account,
    workspace_id: i64,
    product_id: Option<i64>,
) -> Result<bool, sqlx::Error> {
    if account.role != Role::ProductOwner {
        return Ok(account.role.is_bauherr() && may_work_in(db, account, workspace_id).await?);
    }
    Ok(match assignment_of(db, account, workspace_id).await? {
        None => false,
        Some(Assignment::Workspace) => true,
        Some(Assignment::Products(products)) => {
            product_id.is_some_and(|product| products.contains(&product))
        }
    })
}

pub async fn is_archived(db: impl PgExecutor<'_>, workspace_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspaces WHERE id = $1 AND archived_at IS NOT NULL)",
    )
    .bind(workspace_id)
    .fetch_one(db)
    .await
}

/// The live Workspaces the account may use, by name: all for an Admin, the memberships otherwise. A Product
/// owner has a membership exactly where they have an assignment.
pub async fn workspaces_of(
    db: impl PgExecutor<'_>,
    account: &Account,
) -> Result<Vec<WorkspaceRef>, sqlx::Error> {
    sqlx::query_as(
        "SELECT w.id, w.slug, w.name FROM workspaces w
         WHERE w.archived_at IS NULL
           AND ($2 OR EXISTS (SELECT 1 FROM memberships m WHERE m.account_id = $1 AND m.workspace_id = w.id))
         ORDER BY w.name, w.id",
    )
    .bind(account.id)
    .bind(account.role == Role::Admin)
    .fetch_all(db)
    .await
}

/// The Workspace the `bauherr-ws` cookie names, else the first.
pub fn current(workspaces: &[WorkspaceRef], slug: Option<&str>) -> Option<WorkspaceRef> {
    workspaces
        .iter()
        .find(|workspace| Some(workspace.slug.as_str()) == slug)
        .or_else(|| workspaces.first())
        .cloned()
}
