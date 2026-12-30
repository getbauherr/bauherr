//! What the done tickets cost, per stage and per ticket.

use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::events::Stage;
use crate::lifecycle::Role;
use crate::limits::read::words;
use crate::runs::schema::RunStatus;

use super::fsum;
use super::insights::median;
use super::time_split::TicketTime;
use super::ts::ts_words;

words! {
    pub enum CostKey {
        Intake = "intake",
        Brief = "brief",
        Build = "build",
        Review = "review",
        Verify = "verify",
    }
}

ts_words!(CostKey);

pub const COST_ROWS: [CostKey; 5] = [
    CostKey::Intake,
    CostKey::Brief,
    CostKey::Build,
    CostKey::Review,
    CostKey::Verify,
];
pub const TOP: usize = 3;

/// A run with its measured cost; `cost_usd` is set only for costs the gateway measured.
#[derive(Debug, Clone, PartialEq)]
pub struct RunCost {
    pub id: i64,
    pub stage: Stage,
    pub role: Role,
    pub status: RunStatus,
    pub cost_usd: Option<f64>,
    pub cost_source: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub seconds: f64,
    pub claimed: bool,
    pub created_at: DateTime<Utc>,
}

/// The cost a stored run counts for: only what the gateway measured.
pub fn measured_cost(cost_usd: Option<f64>, cost_source: Option<&str>) -> Option<f64> {
    cost_usd.filter(|_| cost_source == Some("gateway"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct TicketData {
    pub record_id: i64,
    pub product_id: i64,
    pub number: i64,
    pub title: String,
    pub time: TicketTime,
    pub runs: Vec<RunCost>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TicketCost {
    pub cost_usd: Option<f64>,
    pub measured: usize,
    pub runs: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostRow {
    pub key: CostKey,
    pub runs: usize,
    pub measured: usize,
    pub cost_usd: f64,
    pub per_ticket: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TopTicket {
    pub cost_usd: Option<f64>,
    pub measured: usize,
    pub runs: usize,
    pub record_id: i64,
    pub number: i64,
    pub title: String,
    pub verify_rounds: usize,
    pub lead_seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostTotal {
    pub runs: usize,
    pub measured: usize,
    pub cost_usd: f64,
    pub median_per_ticket: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TicketCounts {
    pub all: usize,
    pub measured: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CostSummary {
    pub rows: Vec<CostRow>,
    pub total: CostTotal,
    pub tickets: TicketCounts,
    pub top: Vec<TopTicket>,
}

/// The row a run is counted in; runs of other stages are left out.
pub fn key_of(stage: Stage, role: Role) -> Option<CostKey> {
    match (stage, role) {
        (Stage::Verify, Role::Reviewer) => Some(CostKey::Review),
        (Stage::Verify, _) => Some(CostKey::Verify),
        (Stage::Intake, _) => Some(CostKey::Intake),
        (Stage::Brief, _) => Some(CostKey::Brief),
        (Stage::Build, _) => Some(CostKey::Build),
        _ => None,
    }
}

fn worked(runs: &[RunCost]) -> Vec<&RunCost> {
    runs.iter().filter(|run| run.claimed).collect()
}

fn cost_of_refs(claimed: &[&RunCost]) -> TicketCost {
    let priced: Vec<f64> = claimed.iter().filter_map(|run| run.cost_usd).collect();
    TicketCost {
        cost_usd: (!priced.is_empty()).then(|| priced.iter().sum()),
        measured: priced.len(),
        runs: claimed.len(),
    }
}

/// Only claimed runs count; the cost is `None` when none of them was priced, never zero.
pub fn cost_of(runs: &[RunCost]) -> TicketCost {
    cost_of_refs(&worked(runs))
}

#[allow(clippy::cast_precision_loss)]
fn row_of(key: CostKey, tickets: &[TicketData]) -> CostRow {
    let costs: Vec<TicketCost> = tickets
        .iter()
        .map(|ticket| {
            let runs: Vec<&RunCost> = worked(&ticket.runs)
                .into_iter()
                .filter(|run| key_of(run.stage, run.role) == Some(key))
                .collect();
            cost_of_refs(&runs)
        })
        .collect();
    let priced: Vec<f64> = costs.iter().filter_map(|cost| cost.cost_usd).collect();
    let cost_usd = fsum(priced.iter().copied());
    CostRow {
        key,
        runs: costs.iter().map(|cost| cost.runs).sum(),
        measured: costs.iter().map(|cost| cost.measured).sum(),
        cost_usd,
        per_ticket: (!priced.is_empty()).then_some(cost_usd / priced.len() as f64),
    }
}

pub fn summarize_cost(tickets: &[TicketData]) -> CostSummary {
    let rows: Vec<CostRow> = COST_ROWS.iter().map(|key| row_of(*key, tickets)).collect();
    let mut measured: Vec<(&TicketData, TicketCost)> = tickets
        .iter()
        .map(|ticket| (ticket, cost_of(&ticket.runs)))
        .filter(|(_, cost)| cost.cost_usd.is_some())
        .collect();
    let medians: Vec<f64> = measured
        .iter()
        .map(|(_, cost)| cost.cost_usd.unwrap_or(0.0))
        .collect();
    let count = measured.len();
    measured.sort_by(|a, b| {
        b.1.cost_usd
            .unwrap_or(0.0)
            .total_cmp(&a.1.cost_usd.unwrap_or(0.0))
    });
    let top = measured
        .into_iter()
        .take(TOP)
        .map(|(ticket, cost)| TopTicket {
            cost_usd: cost.cost_usd,
            measured: cost.measured,
            runs: cost.runs,
            record_id: ticket.record_id,
            number: ticket.number,
            title: ticket.title.clone(),
            verify_rounds: ticket.time.verify_rounds,
            lead_seconds: ticket.time.seconds,
        })
        .collect();
    CostSummary {
        total: CostTotal {
            runs: rows.iter().map(|row| row.runs).sum(),
            measured: rows.iter().map(|row| row.measured).sum(),
            cost_usd: fsum(rows.iter().map(|row| row.cost_usd)),
            median_per_ticket: median(&medians),
        },
        tickets: TicketCounts {
            all: tickets.len(),
            measured: count,
        },
        rows,
        top,
    }
}
