//! The append-only log of a Ticket. The id order is the order of the events.

use bauherr_core::events::{Actor, AppEvent, parse_event};
use bauherr_core::record::guard::RecordError;
use bauherr_core::record::schema::describe_issue;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgExecutor};

use super::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub event: AppEvent,
    pub actor: Actor,
    /// Who of that kind: the account id of an owner, the run id of an agent.
    pub actor_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub id: i64,
    pub record_id: i64,
    pub event: AppEvent,
    pub actor: Actor,
    pub actor_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    record_id: i64,
    #[sqlx(rename = "type")]
    kind: String,
    actor: String,
    actor_id: Option<String>,
    data: Value,
    created_at: DateTime<Utc>,
}

fn stored(row: EventRow) -> Result<StoredEvent> {
    let corrupt = |issue: &str| {
        RecordError::CorruptRecord(format!(
            "Event {} of record {} does not parse at {issue}: repair the stored data.",
            row.id, row.record_id
        ))
    };
    let event = parse_event(&row.kind, Some(&row.data))
        .map_err(|error| corrupt(&describe_issue(&error.issues)))?;
    let actor = Actor::from_word(&row.actor).ok_or_else(|| corrupt("actor: unknown actor"))?;
    Ok(StoredEvent {
        id: row.id,
        record_id: row.record_id,
        event,
        actor,
        actor_id: row.actor_id,
        created_at: row.created_at,
    })
}

/// Appends the event as the log takes it (trimmed, inside every limit) and returns it as stored. An event
/// that names the pull request of the Ticket (`build.submitted`, `pull.adopted`) also sets `records.pr`.
pub async fn append_event(
    db: impl PgExecutor<'_>,
    record_id: i64,
    new: &NewEvent,
) -> Result<StoredEvent> {
    let valid = new.event.checked()?;
    let pr = match &valid {
        AppEvent::BuildSubmitted { pr, .. } | AppEvent::PullAdopted { pr, .. } => Some(*pr),
        _ => None,
    };
    let row: Option<EventRow> = sqlx::query_as(
        "WITH inserted AS (
           INSERT INTO events (workspace_id, record_id, type, actor, actor_id, data)
           SELECT workspace_id, id, $2, $3, $4, $5 FROM records WHERE id = $1
           RETURNING id, record_id, type, actor, actor_id, data, created_at
         ), linked AS (
           UPDATE records SET pr = $6, updated_at = now() WHERE id = $1 AND $6 IS NOT NULL
         )
         SELECT id, record_id, type, actor, actor_id, data, created_at FROM inserted",
    )
    .bind(record_id)
    .bind(valid.kind().as_str())
    .bind(new.actor.as_str())
    .bind(new.actor_id.as_deref())
    .bind(valid.data())
    .bind(pr)
    .fetch_optional(db)
    .await?;
    let row = row.ok_or_else(|| {
        RecordError::RecordNotFound(format!("Record {record_id} does not exist: check the id."))
    })?;
    stored(row)
}

/// The events of the record in order. A stored event that no longer parses fails the read with
/// `CorruptRecord` naming the event.
pub async fn read_events(db: impl PgExecutor<'_>, record_id: i64) -> Result<Vec<StoredEvent>> {
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT id, record_id, type, actor, actor_id, data, created_at FROM events WHERE record_id = $1 ORDER BY id",
    )
    .bind(record_id)
    .fetch_all(db)
    .await?;
    rows.into_iter().map(stored).collect()
}
