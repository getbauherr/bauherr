//! Applying a Retro's outcome: the Memory documents get the kept changes, the kept tickets are opened on the forge.
//!
//! Every step is stored before the next, so an apply that stopped half way continues where it stopped:
//! a saved document is skipped, a ticket with a number is not opened again, and the forge finds an issue
//! it already opened by its reference.

use bauherr_core::retro::changes::apply_kept;
use bauherr_core::retro::outcome::{
    NO_OUTCOME, check_person, ensure_decided, issue_of, kept_documents, ready_to_apply,
};
use bauherr_core::retro::schema::{Decision, Outcome, OutcomeTicket, Repo, RetroError, RetroState};

use super::outcome::target_of;
use super::store::{Retro, load_retro, save_outcome};
use super::{Error, Result, Who};
use crate::forge_io::writer::{ForgeWriter, NewIssue, ProductTarget};
use crate::state::AppState;
use crate::store::memory::{DocumentReason, read_document, save_document};

async fn factory_target(state: &AppState, workspace: i64) -> Result<ProductTarget> {
    let repo = &state.config.factory_repo;
    let product: Option<i64> = sqlx::query_scalar(
        "SELECT product_id FROM ticket_sources WHERE workspace_id = $1 AND lower(repo) = $2
         ORDER BY id LIMIT 1",
    )
    .bind(workspace)
    .bind(repo.to_lowercase())
    .fetch_optional(&state.pool)
    .await?;
    let product = product.ok_or_else(|| {
        RetroError::Invalid(format!(
            "Connect {repo} as a Product first: factory tickets open there."
        ))
    })?;
    Ok(ProductTarget { workspace, product })
}

async fn save_documents(
    state: &AppState,
    who: &Who,
    retro: &Retro,
    outcome: Outcome,
) -> Result<Outcome> {
    let mut current = outcome;
    let documents: Vec<_> = kept_documents(&current).cloned().collect();
    for document in documents {
        if current.saved.contains(&document.scope) {
            continue;
        }
        let target = target_of(retro, document.scope);
        let body = apply_kept(
            &read_document(&state.pool, target).await?,
            &document.changes,
        );
        let mut conn = state.pool.acquire().await?;
        save_document(&mut conn, &who.person, target, &body, DocumentReason::Retro).await?;
        drop(conn);
        current.saved.push(document.scope);
        save_outcome(&state.pool, retro.id, &current, RetroState::Outcome).await?;
    }
    Ok(current)
}

async fn open_ticket(
    state: &AppState,
    writer: &ForgeWriter,
    retro: &Retro,
    ticket: &OutcomeTicket,
) -> Result<i64> {
    let target = match ticket.repo {
        Repo::Factory => factory_target(state, retro.workspace).await?,
        Repo::Product => ProductTarget {
            workspace: retro.workspace,
            product: retro.product,
        },
    };
    let day = retro.at.format("%Y-%m-%d").to_string();
    let (body, reference) = issue_of(ticket, retro.id, &day);
    let issue = writer
        .open_issue(
            target,
            &NewIssue {
                title: ticket.title.clone(),
                body,
                reference,
            },
        )
        .await?;
    Ok(issue.number)
}

async fn open_tickets(
    state: &AppState,
    writer: &ForgeWriter,
    retro: &Retro,
    outcome: Outcome,
) -> Result<Outcome> {
    let mut current = outcome;
    for at in 0..current.tickets.len() {
        let ticket = current.tickets[at].clone();
        if ticket.decision != Decision::Keep || ticket.number.is_some() {
            continue;
        }
        let number = open_ticket(state, writer, retro, &ticket).await?;
        current.tickets[at].number = Some(number);
        save_outcome(&state.pool, retro.id, &current, RetroState::Outcome).await?;
    }
    Ok(current)
}

/// Applies the outcome. An applied Retro answers its outcome again without any check. Otherwise: only a
/// Bauherr applies, a kept change to the Factory document needs an Admin, and nothing may be undecided.
/// The writer is the one tickets are opened through.
pub async fn apply_retro(
    state: &AppState,
    writer: &ForgeWriter,
    who: &Who,
    retro: i64,
) -> Result<Outcome> {
    let no_outcome = || Error::from(RetroError::NotFound(NO_OUTCOME.to_owned()));
    let retro = load_retro(&state.pool, who.workspace, retro)
        .await?
        .ok_or_else(no_outcome)?;
    let Some(outcome) = ready_to_apply(retro.state, retro.outcome.as_ref())?.cloned() else {
        return retro.outcome.ok_or_else(no_outcome);
    };
    check_person(&who.person, who.workspace, &outcome)?;
    ensure_decided(&outcome)?;
    let saved = save_documents(state, who, &retro, outcome).await?;
    let done = open_tickets(state, writer, &retro, saved).await?;
    save_outcome(&state.pool, retro.id, &done, RetroState::Applied).await?;
    Ok(done)
}
