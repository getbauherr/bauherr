//! The figures of a range of time: the tickets accepted in it, what happened to each, and the report
//! that compares the range with the ones before.

use std::collections::HashMap;

use bauherr_core::insights::figures::{Axis, EventAt, RunFact, TicketFacts, counts_in, ticket_of};
use bauherr_core::insights::range::Range;
use bauherr_core::insights::report::{RangeReport, earlier_ranges, range_report};
use bauherr_core::views::cost_view::measured_cost;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

use crate::views::sql::{accepting_list, scope_sql};

/// Which tickets count: those of the Workspace (and Product) accepted inside the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FigureFilter {
    pub workspace: i64,
    pub product: Option<i64>,
    pub range: Range,
}

#[derive(FromRow)]
struct EventRow {
    record_id: i64,
    #[sqlx(rename = "type")]
    kind: String,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct RunRow {
    record_id: i64,
    status: String,
    cost_micro_usd: Option<i64>,
    cost_source: Option<String>,
}

#[derive(Deserialize)]
struct Finding {
    axis: Axis,
}

#[derive(FromRow)]
struct FindingRow {
    id: i64,
    findings: Option<Json<Vec<Finding>>>,
}

macro_rules! accepted_sql {
    () => {
        concat!(
            "SELECT e.record_id FROM events e JOIN records r ON r.id = e.record_id WHERE ",
            scope_sql!("$1", "$2"),
            " AND e.type IN (",
            accepting_list!(),
            ") AND e.created_at >= $3 AND e.created_at < $4"
        )
    };
}

/// The tickets accepted inside the range, by record id, with the facts the figures are made of.
pub async fn load_tickets(
    db: &mut PgConnection,
    filter: &FigureFilter,
) -> sqlx::Result<Vec<TicketFacts>> {
    let Range { from, to } = filter.range;
    let events: Vec<EventRow> = sqlx::query_as(concat!(
        "SELECT record_id, type, created_at FROM events WHERE record_id IN (",
        accepted_sql!(),
        ") ORDER BY id"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *db)
    .await?;
    let runs: Vec<RunRow> = sqlx::query_as(concat!(
        "SELECT record_id, status, cost_micro_usd, cost_source FROM stage_runs WHERE record_id IN (",
        accepted_sql!(),
        ")"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *db)
    .await?;
    let records: Vec<FindingRow> = sqlx::query_as(concat!(
        "SELECT id, data -> 'findings' AS findings FROM records WHERE id IN (",
        accepted_sql!(),
        ")"
    ))
    .bind(filter.workspace)
    .bind(filter.product)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *db)
    .await?;
    let mut events_of: HashMap<i64, Vec<EventAt<'_>>> = HashMap::new();
    for row in &events {
        events_of.entry(row.record_id).or_default().push(EventAt {
            kind: &row.kind,
            at: row.created_at,
        });
    }
    let mut runs_of: HashMap<i64, Vec<RunFact<'_>>> = HashMap::new();
    for row in &runs {
        #[allow(clippy::cast_precision_loss)]
        let cost = row.cost_micro_usd.map(|micro| micro as f64 / 1_000_000.0);
        runs_of.entry(row.record_id).or_default().push(RunFact {
            status: &row.status,
            cost_usd: measured_cost(cost, row.cost_source.as_deref()),
        });
    }
    let mut tickets: Vec<TicketFacts> = records
        .iter()
        .filter_map(|record| {
            let axes: Vec<Axis> = record
                .findings
                .as_ref()
                .map(|findings| findings.0.iter().map(|finding| finding.axis).collect())
                .unwrap_or_default();
            ticket_of(
                record.id,
                events_of.get(&record.id).map_or(&[][..], Vec::as_slice),
                runs_of.get(&record.id).map_or(&[][..], Vec::as_slice),
                &axes,
            )
        })
        .filter(|ticket| counts_in(ticket, filter.range))
        .collect();
    tickets.sort_by_key(|ticket| ticket.record_id);
    Ok(tickets)
}

/// The report of the range: its figures against the range before, and what is far off against the three
/// ranges before it.
pub async fn load_range_report(
    db: &mut PgConnection,
    filter: &FigureFilter,
) -> sqlx::Result<RangeReport> {
    let tickets = load_tickets(db, filter).await?;
    let mut earlier = Vec::new();
    for range in earlier_ranges(filter.range) {
        earlier.push(load_tickets(db, &FigureFilter { range, ..*filter }).await?);
    }
    Ok(range_report(filter.range, tickets, &earlier))
}
