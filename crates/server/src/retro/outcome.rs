//! The outcome of a Retro: built from what was agreed, then kept, discarded and edited by the owner.

use bauherr_core::retro::memory::{DOCUMENT_SCOPES, DocumentScope};
use bauherr_core::retro::outcome;
use bauherr_core::retro::prompt::proposals_of;
use bauherr_core::retro::schema::{Decision, Outcome, RetroError, RetroState};
use sqlx::PgPool;

use super::converse::open;
use super::store::{Retro, messages_of, save_outcome};
use super::{Result, Who};
use crate::store::memory::{DocumentTarget, read_document};

/// The document a scope names for this Retro.
pub fn target_of(retro: &Retro, scope: DocumentScope) -> DocumentTarget {
    match scope {
        DocumentScope::Factory => DocumentTarget::Factory,
        DocumentScope::Workspace => DocumentTarget::Workspace {
            workspace: retro.workspace,
        },
        DocumentScope::Product => DocumentTarget::Product {
            workspace: retro.workspace,
            product: retro.product,
        },
    }
}

/// Builds the outcome from the agreed proposals against the documents as they stand now and stores it. What
/// the owner decided or edited in an earlier outcome stays. An applied Retro is refused.
pub async fn build_outcome(pool: &PgPool, who: &Who, retro: i64) -> Result<Outcome> {
    let retro = open(pool, who, retro).await?;
    let known = proposals_of(&messages_of(pool, retro.id).await?);
    let [factory, workspace, product] = DOCUMENT_SCOPES;
    let bases = [
        read_document(pool, target_of(&retro, factory)).await?,
        read_document(pool, target_of(&retro, workspace)).await?,
        read_document(pool, target_of(&retro, product)).await?,
    ];
    let outcome = outcome::build_outcome(
        retro.state,
        &retro.agreed,
        &known,
        &bases,
        retro.outcome.as_ref(),
    )?;
    save_outcome(pool, retro.id, &outcome, RetroState::Outcome).await?;
    Ok(outcome)
}

async fn update(
    pool: &PgPool,
    who: &Who,
    retro: i64,
    change: impl FnOnce(RetroState, Option<&Outcome>) -> std::result::Result<Outcome, RetroError>,
) -> Result<Outcome> {
    let retro = open(pool, who, retro).await?;
    let next = change(retro.state, retro.outcome.as_ref())?;
    save_outcome(pool, retro.id, &next, retro.state).await?;
    Ok(next)
}

/// Keeps or discards one change.
pub async fn decide_change(
    pool: &PgPool,
    who: &Who,
    retro: i64,
    id: &str,
    decision: Decision,
) -> Result<Outcome> {
    update(pool, who, retro, |state, outcome| {
        outcome::decide_change(state, outcome, id, decision)
    })
    .await
}

/// Rewrites the text a change adds; an empty text is refused.
pub async fn edit_change(
    pool: &PgPool,
    who: &Who,
    retro: i64,
    id: &str,
    add: &str,
) -> Result<Outcome> {
    update(pool, who, retro, |state, outcome| {
        outcome::edit_change(state, outcome, id, add)
    })
    .await
}

/// Keeps or discards one ticket.
pub async fn decide_ticket(
    pool: &PgPool,
    who: &Who,
    retro: i64,
    id: &str,
    decision: Decision,
) -> Result<Outcome> {
    update(pool, who, retro, |state, outcome| {
        outcome::decide_ticket(state, outcome, id, decision)
    })
    .await
}
