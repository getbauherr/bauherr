//! The Workspace lifecycle: live, archived for 14 days, purged. Archive and restore are Admin only and
//! leave an audit row; purge runs from the schedule.

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgExecutor};

use super::audit::{WORKSPACE_DELETE, WORKSPACE_PURGE, WORKSPACE_RESTORE, touch};
use super::{Error, Result, Services};
use crate::api::extract::{Account, Role};
use crate::db;
use crate::gateway::files::remove_workspace_providers;

pub const RESTORE_DAYS: i64 = 14;
pub const ADMIN_ONLY: &str = "Only an Admin can delete or restore a Workspace.";
const ARCHIVE_LOCK: &str = "workspace-archive";

#[derive(FromRow)]
struct Named {
    id: i64,
    slug: String,
    name: String,
    archived_at: Option<DateTime<Utc>>,
    purge_at: Option<DateTime<Utc>>,
}

impl Named {
    fn detail(&self) -> Value {
        json!({ "id": self.id, "slug": self.slug, "name": self.name })
    }
}

fn assert_admin(actor: &Account) -> Result<()> {
    if actor.role == Role::Admin {
        Ok(())
    } else {
        Err(Error::refused(ADMIN_ONLY))
    }
}

async fn lock(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(ARCHIVE_LOCK)
        .execute(conn)
        .await?;
    Ok(())
}

async fn named(conn: &mut PgConnection, id: i64) -> Result<Option<Named>, sqlx::Error> {
    sqlx::query_as("SELECT id, slug, name, archived_at, purge_at FROM workspaces WHERE id = $1")
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// Hides the Workspace and stops its work at once: the gateway key is dropped here and at the gateway,
/// every open agent session ends, and an audit row is written. `typed_name` must be the Workspace
/// name. It can be restored for 14 days. The last live Workspace cannot be archived.
pub async fn archive(sv: &Services<'_>, actor: &Account, id: i64, typed_name: &str) -> Result<()> {
    assert_admin(actor)?;
    let slug = db::transaction(sv.pool, async |conn: &mut PgConnection| {
        lock(conn).await?;
        let ws = named(conn, id)
            .await?
            .filter(|ws| ws.archived_at.is_none())
            .ok_or_else(|| Error::refused("Workspace not found."))?;
        if typed_name != ws.name {
            return Err(Error::refused("Type the Workspace name to confirm."));
        }
        let another: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspaces WHERE archived_at IS NULL AND id <> $1)",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
        if !another {
            return Err(Error::refused("You cannot delete your last Workspace."));
        }
        sqlx::query(
            "UPDATE workspaces SET archived_at = $2, purge_at = $3, gateway_key = NULL, updated_at = $2
             WHERE id = $1",
        )
        .bind(id)
        .bind(sv.now)
        .bind(sv.now + TimeDelta::days(RESTORE_DAYS))
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "UPDATE agent_sessions SET disconnected_at = $2, end_reason = 'disconnect', updated_at = $2
             WHERE workspace_id = $1 AND disconnected_at IS NULL",
        )
        .bind(id)
        .bind(sv.now)
        .execute(&mut *conn)
        .await?;
        touch(&mut *conn, None, WORKSPACE_DELETE, &actor.email, sv.now, &ws.detail()).await?;
        if sv.gateway.enabled() {
            sv.gateway.delete_key(&ws.slug).await?;
        }
        Ok(ws.slug)
    })
    .await?;
    if sv.gateway.enabled()
        && let Err(error) = sv.gateway.render_models(sv.pool, sv.keys).await
    {
        tracing::error!(%error, slug, "workspace archived; gateway models not re-rendered");
    }
    Ok(())
}

/// Brings an archived Workspace back while it is not due for purging. Its gateway key stays gone: rotate
/// the key to get a new one.
pub async fn restore(sv: &Services<'_>, actor: &Account, id: i64) -> Result<()> {
    assert_admin(actor)?;
    db::transaction(sv.pool, async |conn: &mut PgConnection| {
        lock(conn).await?;
        let ws = named(conn, id)
            .await?
            .filter(|ws| ws.archived_at.is_some() && ws.purge_at.is_none_or(|due| due > sv.now))
            .ok_or_else(|| Error::refused("This Workspace cannot be restored."))?;
        sqlx::query(
            "UPDATE workspaces SET archived_at = NULL, purge_at = NULL, updated_at = $2 WHERE id = $1",
        )
        .bind(id)
        .bind(sv.now)
        .execute(&mut *conn)
        .await?;
        touch(&mut *conn, Some(id), WORKSPACE_RESTORE, &actor.email, sv.now, &ws.detail()).await
    })
    .await?;
    if sv.gateway.enabled()
        && let Err(error) = sv.gateway.render_models(sv.pool, sv.keys).await
    {
        tracing::error!(%error, workspace = id, "workspace restored; gateway models not re-rendered");
    }
    Ok(())
}

/// Deletes an archived Workspace that is due, with everything it owns. People and the audit rows stay:
/// memberships go with the Workspace, audit rows lose only their link to it. `false` when the Workspace
/// is not archived or not due yet; any error rolls everything back.
pub async fn purge(sv: &Services<'_>, id: i64) -> Result<bool> {
    let purged = db::transaction(sv.pool, async |conn: &mut PgConnection| {
        lock(conn).await?;
        let due = named(conn, id)
            .await?
            .filter(|ws| ws.archived_at.is_some() && ws.purge_at.is_some_and(|at| at <= sv.now));
        let Some(ws) = due else {
            return Ok::<_, Error>(None);
        };
        sqlx::query(
            "DELETE FROM human_touches WHERE workspace_id = $1 AND kind NOT LIKE 'workspace:%'",
        )
        .bind(id)
        .execute(&mut *conn)
        .await?;
        sqlx::query("DELETE FROM workspaces WHERE id = $1")
            .bind(id)
            .execute(&mut *conn)
            .await?;
        touch(
            &mut *conn,
            None,
            WORKSPACE_PURGE,
            "system",
            sv.now,
            &ws.detail(),
        )
        .await?;
        Ok(Some(ws.slug))
    })
    .await?;
    let Some(slug) = purged else {
        return Ok(false);
    };
    if sv.gateway.enabled() {
        if let Err(error) = remove_workspace_providers(&sv.gateway.config_dir(), &slug).await {
            tracing::error!(%error, slug, "workspace purged; provider files not removed");
        }
        if let Err(error) = sv.gateway.render_models(sv.pool, sv.keys).await {
            tracing::error!(%error, slug, "workspace purged; gateway models not re-rendered");
        }
    }
    Ok(true)
}

/// Purges every archived Workspace that is due; one that fails is logged and tried again next time.
pub async fn purge_due(sv: &Services<'_>) -> Result<Vec<i64>> {
    let due: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM workspaces WHERE archived_at IS NOT NULL AND purge_at <= $1 ORDER BY id",
    )
    .bind(sv.now)
    .fetch_all(sv.pool)
    .await?;
    let mut purged = Vec::new();
    for id in due {
        match purge(sv, id).await {
            Ok(true) => purged.push(id),
            Ok(false) => {}
            Err(error) => {
                tracing::error!(%error, workspace = id, "workspace purge failed; retried on the next run");
            }
        }
    }
    Ok(purged)
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct ArchivedWorkspace {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub archived_at: DateTime<Utc>,
    pub purge_at: DateTime<Utc>,
}

/// Archived Workspaces, the most recently archived first.
pub async fn archived_workspaces(db: impl PgExecutor<'_>) -> Result<Vec<ArchivedWorkspace>> {
    Ok(sqlx::query_as(
        "SELECT id, name, slug, archived_at, purge_at FROM workspaces
         WHERE archived_at IS NOT NULL ORDER BY archived_at DESC, id DESC",
    )
    .fetch_all(db)
    .await?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, FromRow)]
pub struct DeleteImpact {
    pub products: i64,
    pub sessions: i64,
    pub connections: i64,
}

/// What archiving the Workspace would stop, for the confirm dialog.
pub async fn delete_impact(db: impl PgExecutor<'_>, workspace: i64) -> Result<DeleteImpact> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM products WHERE workspace_id = $1) AS products,
                (SELECT count(*) FROM agent_sessions
                 WHERE workspace_id = $1 AND disconnected_at IS NULL) AS sessions,
                (SELECT count(*) FROM connections WHERE workspace_id = $1) AS connections",
    )
    .bind(workspace)
    .fetch_one(db)
    .await?)
}
