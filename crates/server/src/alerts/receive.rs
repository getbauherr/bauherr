use bauherr_core::record::schema::{RecordSource, RecordType};
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool};

use super::parse::{Alert, Severity, fingerprint_hash};
use super::store::{alert_ticket_count, open_alert_ticket, recent_alert_tickets};
use super::text::{comment_body, issue_body, issue_title};
use super::{AlertError, Outcome};
use crate::db;
use crate::forge_io::writer::{ForgeWriter, NewIssue, ProductTarget};
use crate::requests::source_of;
use crate::store::records::{NewRecord, create_record, set_rank};

pub const ALERT_REPORTER: &str = "production alert";
pub const NEW_TICKETS_PER_HOUR: i64 = 20;
const STORM_FINGERPRINT: &str = "alert-storm";

fn storm_of(alert: &Alert) -> Alert {
    Alert {
        title: format!("More than {NEW_TICKETS_PER_HOUR} new alerts in an hour"),
        description: format!("Not opened as tickets. Latest: {}", alert.title),
        severity: Severity::High,
        fingerprint: STORM_FINGERPRINT.to_owned(),
        url: None,
        resolved: false,
    }
}

/// The outcome, or `None` when the hourly cap of new alert Tickets is reached.
async fn within_cap(
    pool: &PgPool,
    writer: &ForgeWriter,
    at: ProductTarget,
    now: DateTime<Utc>,
    alert: &Alert,
) -> Result<Option<Outcome>, AlertError> {
    let hash = fingerprint_hash(&alert.fingerprint);
    let storm = fingerprint_hash(STORM_FINGERPRINT);
    db::transaction(pool, async |conn: &mut PgConnection| {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('alert'), hashtext($1))")
            .bind(format!("{}:{hash}", at.product))
            .execute(&mut *conn)
            .await?;
        if let Some(open) = open_alert_ticket(&mut *conn, at.product, &hash).await? {
            writer
                .comment_on_issue(at, open.number, &comment_body(alert))
                .await?;
            return Ok(Some(Outcome::Commented));
        }
        if alert.resolved {
            return Ok(Some(Outcome::Ignored));
        }
        let recent = recent_alert_tickets(&mut *conn, at.product, &storm, now).await?;
        if hash != storm && recent >= NEW_TICKETS_PER_HOUR {
            return Ok(None);
        }
        let earlier = alert_ticket_count(&mut *conn, at.product, &hash).await?;
        let issue = writer
            .open_issue(
                at,
                &NewIssue {
                    title: issue_title(alert),
                    body: issue_body(alert),
                    reference: format!("bauherr-alert-{}-{}-{earlier}", at.product, &hash[..16]),
                },
            )
            .await?;
        let (forge, repo) = source_of(conn, at.workspace, at.product).await?;
        let stored = create_record(
            conn,
            &NewRecord {
                workspace: at.workspace,
                product: at.product,
                source: RecordSource {
                    forge,
                    repo,
                    number: issue.number,
                    reporter: ALERT_REPORTER.to_owned(),
                    reporter_role: None,
                    external: true,
                    backlog: false,
                    adopted: None,
                    readiness: None,
                    alert: Some(hash.clone()),
                },
                kind: RecordType::Bug,
            },
        )
        .await?;
        set_rank(&mut *conn, stored.id, alert.severity.rank()).await?;
        Ok::<_, AlertError>(Some(Outcome::Opened))
    })
    .await
}

/// Turns one alert into a comment on its open Ticket, nothing (a resolved alert without one), or a new
/// Ticket. More than 20 new alert Tickets in an hour become one storm Ticket.
pub async fn receive_alert(
    pool: &PgPool,
    writer: &ForgeWriter,
    at: ProductTarget,
    now: DateTime<Utc>,
    alert: &Alert,
) -> Result<Outcome, AlertError> {
    if let Some(outcome) = within_cap(pool, writer, at, now, alert).await? {
        return Ok(outcome);
    }
    let storm = storm_of(alert);
    let stored = within_cap(pool, writer, at, now, &storm).await?;
    Ok(stored.unwrap_or(Outcome::Ignored))
}
