use bauherr_core::readiness::{
    CheckId, Finding, Fix, HELD_UP_DAYS, Held, HeldUp, ReleaseMode, Status, Stay, evaluate,
    held_up, release_blocked,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use ts_rs::TS;

use super::load::{FactsFilter, load_facts};
use super::tickets::{OpenTicket, open_ticket_of, opened_tickets};
use crate::store::Result;
use crate::views::time_load::done_tickets;

/// A finding with the open ticket made for it, when the fix is a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ReadinessItem {
    #[serde(flatten)]
    pub finding: Finding,
    pub ticket: Option<OpenTicket>,
}

/// Whether the Product can be released: its mode, and when the factory is the one releasing, whether a
/// release check holds it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "ReleaseOffer")]
pub struct ReleaseState {
    pub mode: ReleaseMode,
    pub blocked: bool,
    pub offered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct HeldView {
    pub tickets: usize,
    pub seconds: f64,
}

/// What checks and queueing held up in the last 30 days.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct HeldUpView {
    pub tickets: usize,
    pub seconds: f64,
    pub checks: HeldView,
    pub queued: HeldView,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessView {
    pub checked_at: Option<String>,
    pub repo: Option<String>,
    pub items: Vec<ReadinessItem>,
    pub gaps: usize,
    pub held_up: HeldUpView,
    pub release: ReleaseState,
}

pub fn release_state_of(mode: ReleaseMode, findings: &[Finding]) -> ReleaseState {
    let factory = mode == ReleaseMode::Factory;
    let blocked = factory && release_blocked(findings);
    ReleaseState {
        mode,
        blocked,
        offered: factory && !blocked,
    }
}

/// One check of a Product, evaluated now; `None` when the Product is not in the Workspace.
pub async fn find_finding(
    conn: &mut PgConnection,
    filter: &FactsFilter,
    check: CheckId,
) -> sqlx::Result<Option<Finding>> {
    Ok(load_facts(conn, filter).await?.and_then(|loaded| {
        evaluate(&loaded.facts)
            .into_iter()
            .find(|entry| entry.id == check)
    }))
}

const fn held_view(held: Held) -> HeldView {
    HeldView {
        tickets: held.tickets,
        seconds: held.seconds,
    }
}

async fn load_held_up(
    conn: &mut PgConnection,
    workspace: i64,
    product: i64,
    now: DateTime<Utc>,
) -> Result<HeldUpView> {
    let tickets = done_tickets(conn, workspace, Some(product), now, HELD_UP_DAYS).await?;
    let stays: Vec<Vec<Stay>> = tickets
        .iter()
        .map(|ticket| {
            ticket
                .time
                .stays
                .iter()
                .map(|stay| bauherr_core::readiness::Stay {
                    stage: stay.stage,
                    ci: stay.split.ci,
                    queued: stay.split.queued,
                })
                .collect()
        })
        .collect();
    let HeldUp {
        tickets,
        seconds,
        checks,
        queued,
    } = held_up(&stays);
    Ok(HeldUpView {
        tickets,
        seconds,
        checks: held_view(checks),
        queued: held_view(queued),
    })
}

/// The readiness of a Product for its settings page; `None` when the Product is not in the Workspace.
pub async fn readiness(
    conn: &mut PgConnection,
    filter: &FactsFilter,
) -> Result<Option<ReadinessView>> {
    let Some(loaded) = load_facts(conn, filter).await? else {
        return Ok(None);
    };
    let opened = opened_tickets(&mut *conn, filter.product).await?;
    let findings = evaluate(&loaded.facts);
    let items: Vec<ReadinessItem> = findings
        .iter()
        .map(|finding| ReadinessItem {
            ticket: match finding.fix {
                Some(Fix::Ticket { .. }) => open_ticket_of(&opened, finding.id),
                _ => None,
            },
            finding: finding.clone(),
        })
        .collect();
    let gaps = items
        .iter()
        .filter(|item| item.finding.status == Status::Gap)
        .count();
    Ok(Some(ReadinessView {
        release: release_state_of(loaded.facts.release_mode, &findings),
        checked_at: loaded.checked_at,
        repo: loaded.repo,
        items,
        gaps,
        held_up: load_held_up(conn, filter.workspace, filter.product, filter.now).await?,
    }))
}
