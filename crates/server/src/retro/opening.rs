//! The opening of a Retro: the figures of its range, loaded from the database.

use bauherr_core::insights::range::Range;
use bauherr_core::retro::opening::build_opening as opening_of;
use bauherr_core::retro::schema::{Counts, Opening};
use sqlx::PgConnection;

use super::Result;
use super::history::{run_count, ticket_titles};
use super::store::retros_of_product;
use crate::insights::{FigureFilter, load_range_report, load_tickets};

fn ids_of(tickets: impl IntoIterator<Item = i64>) -> Vec<i64> {
    tickets.into_iter().collect()
}

/// How many tickets, runs and questions a range holds, for the page that starts a Retro.
pub async fn range_preview(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
    range: Range,
) -> Result<Counts> {
    let filter = FigureFilter {
        workspace,
        product: Some(product),
        range,
    };
    let tickets = load_tickets(&mut *db, &filter).await?;
    let ids = ids_of(tickets.iter().map(|ticket| ticket.record_id));
    Ok(Counts {
        accepted: i64::try_from(tickets.len()).unwrap_or(i64::MAX),
        runs: run_count(&mut *db, &ids).await?,
        questions: tickets.iter().map(|ticket| ticket.questions).sum(),
    })
}

/// The opening of a Retro of the Product over the range: the figures against the range before and the
/// last four Retros, and the tickets far off.
pub async fn build_opening(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
    range: Range,
) -> Result<Opening> {
    let filter = FigureFilter {
        workspace,
        product: Some(product),
        range,
    };
    let report = load_range_report(&mut *db, &filter).await?;
    let earlier: Vec<Option<Opening>> = retros_of_product(&mut *db, workspace, product)
        .await?
        .into_iter()
        .map(|retro| retro.opening)
        .collect();
    let off = ids_of(report.far_off_tickets.iter().map(|ticket| ticket.record_id));
    let titles = ticket_titles(&mut *db, &off).await?;
    let runs = run_count(
        &mut *db,
        &ids_of(report.tickets.iter().map(|ticket| ticket.record_id)),
    )
    .await?;
    Ok(opening_of(&report, &titles, runs, &earlier))
}
