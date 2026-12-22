//! Loads done Tickets with their events and runs, for the time and cost figures.

use std::collections::HashMap;

use bauherr_core::events::{Stage, parse_event};
use bauherr_core::lifecycle::Role;
use bauherr_core::record::guard::RecordError;
use bauherr_core::record::schema::describe_issue;
use bauherr_core::runs::schema::RunStatus;
use bauherr_core::views::cost_view::{RunCost, TicketData, measured_cost};
use bauherr_core::views::time_split::{TimedEvent, TimedRun, time_of};
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection};

use super::sql::{accepting_list, scope_sql};
use crate::store::Result;

#[derive(FromRow)]
struct RecordRow {
    id: i64,
    product_id: i64,
    source_number: i32,
    created_at: DateTime<Utc>,
    title: Option<String>,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    record_id: i64,
    #[sqlx(rename = "type")]
    kind: String,
    data: Value,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct RunRow {
    id: i64,
    record_id: i64,
    stage: String,
    role: String,
    status: String,
    cost_micro_usd: Option<i64>,
    cost_source: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    created_at: DateTime<Utc>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
}

fn corrupt(sentence: String) -> RecordError {
    RecordError::CorruptRecord(sentence)
}

fn timed(row: &EventRow) -> Result<TimedEvent> {
    let event = parse_event(&row.kind, Some(&row.data)).map_err(|error| {
        corrupt(format!(
            "Event {} of record {} does not parse at {}: repair the stored data.",
            row.id,
            row.record_id,
            describe_issue(&error.issues)
        ))
    })?;
    Ok(TimedEvent {
        event,
        at: row.created_at,
    })
}

#[allow(clippy::cast_precision_loss)]
fn run_cost(row: &RunRow) -> Result<RunCost> {
    let word = |what: &str, value: &str| {
        corrupt(format!(
            "Run {} does not parse at {what}: unknown word {value:?}: repair the stored data.",
            row.id
        ))
    };
    let seconds = match (row.started_at, row.finished_at) {
        (Some(started), Some(finished)) => (finished - started).as_seconds_f64(),
        _ => 0.0,
    };
    Ok(RunCost {
        id: row.id,
        stage: Stage::from_word(&row.stage).ok_or_else(|| word("stage", &row.stage))?,
        role: Role::from_word(&row.role).ok_or_else(|| word("role", &row.role))?,
        status: RunStatus::from_word(&row.status).ok_or_else(|| word("status", &row.status))?,
        cost_usd: measured_cost(
            row.cost_micro_usd.map(|micro| micro as f64 / 1_000_000.0),
            row.cost_source.as_deref(),
        ),
        cost_source: row.cost_source.clone(),
        input_tokens: row.input_tokens,
        output_tokens: row.output_tokens,
        seconds,
        claimed: row.started_at.is_some(),
        created_at: row.created_at,
    })
}

/// The records of the Workspace (and Product) with an accepting event since `since`.
pub async fn done_record_ids(
    db: &mut PgConnection,
    workspace: i64,
    product: Option<i64>,
    since: DateTime<Utc>,
) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(concat!(
        "SELECT DISTINCT e.record_id FROM events e JOIN records r ON r.id = e.record_id \
         WHERE ",
        scope_sql!("$1", "$2"),
        " AND e.type IN (",
        accepting_list!(),
        ") AND e.created_at >= $3 ORDER BY e.record_id"
    ))
    .bind(workspace)
    .bind(product)
    .bind(since)
    .fetch_all(db)
    .await
}

/// The time and the runs of each record, in id order, as of `now`. Ids that name no record are left out.
pub async fn load_tickets(
    db: &mut PgConnection,
    record_ids: &[i64],
    now: DateTime<Utc>,
) -> Result<Vec<TicketData>> {
    if record_ids.is_empty() {
        return Ok(Vec::new());
    }
    let records: Vec<RecordRow> = sqlx::query_as(
        "SELECT r.id, r.product_id, r.source_number, r.created_at, i.title FROM records r \
         LEFT JOIN mirror_items i ON i.workspace_id = r.workspace_id AND i.repo = r.source_repo \
           AND i.number = r.source_number AND i.kind = 'issue' \
         WHERE r.id = ANY($1) ORDER BY r.id",
    )
    .bind(record_ids)
    .fetch_all(&mut *db)
    .await?;
    let event_rows: Vec<EventRow> = sqlx::query_as(
        "SELECT id, record_id, type, data, created_at FROM events WHERE record_id = ANY($1) ORDER BY id",
    )
    .bind(record_ids)
    .fetch_all(&mut *db)
    .await?;
    let run_rows: Vec<RunRow> = sqlx::query_as(
        "SELECT id, record_id, stage, role, status, cost_micro_usd, cost_source, input_tokens, output_tokens, \
           created_at, started_at, finished_at FROM stage_runs WHERE record_id = ANY($1) ORDER BY id",
    )
    .bind(record_ids)
    .fetch_all(&mut *db)
    .await?;
    let mut events: HashMap<i64, Vec<TimedEvent>> = HashMap::new();
    for row in event_rows {
        let event = timed(&row)?;
        events.entry(row.record_id).or_default().push(event);
    }
    let mut runs: HashMap<i64, Vec<RunRow>> = HashMap::new();
    for row in run_rows {
        runs.entry(row.record_id).or_default().push(row);
    }
    records
        .into_iter()
        .map(|record| {
            let rows = runs.remove(&record.id).unwrap_or_default();
            let spans: Vec<TimedRun> = rows
                .iter()
                .map(|row| TimedRun {
                    created_at: row.created_at,
                    started_at: row.started_at,
                    finished_at: row.finished_at,
                })
                .collect();
            let timed_events = events.remove(&record.id).unwrap_or_default();
            Ok(TicketData {
                record_id: record.id,
                product_id: record.product_id,
                number: i64::from(record.source_number),
                title: record
                    .title
                    .unwrap_or_else(|| format!("#{}", record.source_number)),
                time: time_of(record.created_at, &timed_events, &spans, now),
                runs: rows.iter().map(run_cost).collect::<Result<_>>()?,
            })
        })
        .collect()
}

/// The Tickets accepted in the last `days` days, with time and cost.
pub async fn done_tickets(
    db: &mut PgConnection,
    workspace: i64,
    product: Option<i64>,
    now: DateTime<Utc>,
    days: i64,
) -> Result<Vec<TicketData>> {
    let since = now - TimeDelta::days(days);
    let found = done_record_ids(db, workspace, product, since).await?;
    let tickets = load_tickets(db, &found, now).await?;
    let from = bauherr_core::views::iso::iso(&since);
    Ok(tickets
        .into_iter()
        .filter(|ticket| {
            ticket
                .time
                .done_at
                .as_deref()
                .is_some_and(|at| *at >= *from)
        })
        .collect())
}
