use bauherr_core::views::stages::TERMINAL_EVENTS;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::PgExecutor;
use ts_rs::TS;

use super::AlertError;
use crate::config::{Keys, Secret};
use crate::secrets::decrypt;

/// A Product that may receive alerts: its Workspace, whether intake is on, and the secret a sender must bring.
#[derive(Debug, Clone)]
pub struct AlertTarget {
    pub workspace: i64,
    pub enabled: bool,
    pub secret: Option<Secret>,
}

/// What the Product settings show about alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlertState {
    pub enabled: bool,
    pub has_secret: bool,
}

/// A Ticket an alert opened that is still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenAlert {
    pub record_id: i64,
    pub number: i64,
}

/// The Product's Workspace, intake switch and decrypted secret; `None` when there is no such Product or its
/// Workspace is archived.
pub async fn alert_target(
    db: impl PgExecutor<'_>,
    keys: &Keys,
    product: i64,
) -> Result<Option<AlertTarget>, AlertError> {
    let row: Option<(i64, Option<bool>, Option<String>)> = sqlx::query_as(
        "SELECT p.workspace_id, p.incident_intake, p.incident_secret FROM products p
         JOIN workspaces w ON w.id = p.workspace_id AND w.archived_at IS NULL WHERE p.id = $1",
    )
    .bind(product)
    .fetch_optional(db)
    .await?;
    let Some((workspace, enabled, secret)) = row else {
        return Ok(None);
    };
    Ok(Some(AlertTarget {
        workspace,
        enabled: enabled == Some(true),
        secret: secret
            .map(|stored| decrypt(keys, &stored).map(Secret::new))
            .transpose()?,
    }))
}

pub async fn alert_state(
    db: impl PgExecutor<'_>,
    workspace: i64,
    product: i64,
) -> sqlx::Result<AlertState> {
    let row: Option<(Option<bool>, bool)> = sqlx::query_as(
        "SELECT incident_intake, incident_secret IS NOT NULL FROM products
         WHERE id = $1 AND workspace_id = $2",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(db)
    .await?;
    let (enabled, has_secret) = row.unwrap_or((Some(false), false));
    Ok(AlertState {
        enabled: enabled == Some(true),
        has_secret,
    })
}

/// The newest Ticket of the alert whose log does not end in a closing event.
pub async fn open_alert_ticket(
    db: impl PgExecutor<'_>,
    product: i64,
    hash: &str,
) -> sqlx::Result<Option<OpenAlert>> {
    let mut ending: Vec<&str> = TERMINAL_EVENTS.iter().map(|event| event.as_str()).collect();
    ending.push("ticket.restored");
    let row: Option<(i64, i32)> = sqlx::query_as(
        "SELECT r.id, r.source_number FROM records r
         WHERE r.product_id = $1 AND r.data->'source'->>'alert' = $2
           AND coalesce((SELECT e.type FROM events e WHERE e.record_id = r.id AND e.type = ANY($3)
                         ORDER BY e.id DESC LIMIT 1), 'ticket.restored') = 'ticket.restored'
         ORDER BY r.id DESC LIMIT 1",
    )
    .bind(product)
    .bind(hash)
    .bind(ending)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(record_id, number)| OpenAlert {
        record_id,
        number: i64::from(number),
    }))
}

/// How many Tickets this alert opened so far.
pub async fn alert_ticket_count(
    db: impl PgExecutor<'_>,
    product: i64,
    hash: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM records WHERE product_id = $1 AND data->'source'->>'alert' = $2",
    )
    .bind(product)
    .bind(hash)
    .fetch_one(db)
    .await
}

/// How many Tickets other alerts than `except` opened in the last hour.
pub async fn recent_alert_tickets(
    db: impl PgExecutor<'_>,
    product: i64,
    except: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM records
         WHERE product_id = $1 AND data->'source'->>'alert' <> $2 AND created_at > $3",
    )
    .bind(product)
    .bind(except)
    .bind(now - TimeDelta::hours(1))
    .fetch_one(db)
    .await
}
