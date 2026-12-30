use bauherr_core::readiness::{ReleaseMode, evaluate};
use bauherr_core::releases::ready::{self as rules, change_facts, refusal_of, tags_of_product};
use bauherr_core::releases::run_steps::TicketRef;
use bauherr_core::releases::version::{Bump, ChangeFacts, bump_of, next_version};
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};
use serde_json::Value;
use sqlx::PgConnection;
use sqlx::types::Json;
use ts_rs::TS;

use super::ProductAt;
use super::merged::{MergedTicket, merged_tickets};
use super::run_store::{done_runs, open_run, unfinished_versions, used_versions};
use super::view::{partition, source_of};
use crate::readiness::{FactsFilter, load_facts, release_state_of};

#[allow(clippy::trivially_copy_pass_by_ref)]
fn bump_word<S: Serializer>(bump: &Bump, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match bump {
        Bump::Major => "major",
        Bump::Minor => "minor",
        Bump::Patch => "patch",
    })
}

/// The version the next release would get; `None` without a release to count from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, rename = "VersionProposal")]
pub struct Proposal {
    pub version: Option<String>,
    #[serde(serialize_with = "bump_word")]
    #[ts(type = "\"major\" | \"minor\" | \"patch\"")]
    pub bump: Bump,
}

/// What a release of the Product would hold now, and why it cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseReady {
    /// The build on staging; empty when staging reports none.
    pub sha: String,
    /// Every version that is taken.
    pub tags: Vec<String>,
    pub tickets: Vec<TicketRef>,
    pub merged: Vec<MergedTicket>,
    pub since: Option<String>,
    pub proposal: Proposal,
    pub refusal: Option<String>,
}

async fn change_facts_of(
    conn: &mut PgConnection,
    tickets: &[MergedTicket],
) -> sqlx::Result<Vec<ChangeFacts>> {
    if tickets.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = tickets.iter().map(|ticket| ticket.record_id).collect();
    let rows: Vec<(i64, Value)> = sqlx::query_as("SELECT id, data FROM records WHERE id = ANY($1)")
        .bind(&ids)
        .fetch_all(conn)
        .await?;
    Ok(tickets
        .iter()
        .map(|ticket| {
            let data = rows.iter().find(|(id, _)| *id == ticket.record_id);
            change_facts(data.map(|(_, data)| data), ticket.breaking)
        })
        .collect())
}

async fn release_mode(
    conn: &mut PgConnection,
    at: ProductAt,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<rules::ReleaseMode>> {
    let filter = FactsFilter {
        workspace: at.workspace,
        product: at.product,
        now,
    };
    Ok(load_facts(conn, &filter).await?.map(|loaded| {
        let state = release_state_of(loaded.facts.release_mode, &evaluate(&loaded.facts));
        rules::ReleaseMode {
            direct: state.mode == ReleaseMode::Direct,
            blocked: state.blocked,
        }
    }))
}

/// What is ready to release, from the stored release state; `None` until the repository was read.
pub async fn ready_to_release(
    conn: &mut PgConnection,
    at: ProductAt,
    now: DateTime<Utc>,
) -> sqlx::Result<Option<ReleaseReady>> {
    let Some(source) = source_of(&mut *conn, at.workspace, at.product).await? else {
        return Ok(None);
    };
    let Some(Json(state)) = source.release_state else {
        return Ok(None);
    };
    let unfinished = unfinished_versions(&mut *conn, at.product).await?;
    let ready = partition(
        &state,
        &merged_tickets(&mut *conn, source.id).await?,
        &unfinished,
    )
    .ready;
    let forge_tags: Vec<String> = state
        .versions
        .iter()
        .map(|version| version.tag.clone())
        .collect();
    let used = used_versions(&mut *conn, at.product).await?;
    let tags = tags_of_product(
        &forge_tags,
        &unfinished,
        &done_runs(&mut *conn, at.product).await?,
        &used,
    );
    let merged: Vec<MergedTicket> = ready
        .tickets
        .into_iter()
        .filter(|ticket| !tags.released.contains(&ticket.record_id))
        .collect();
    let bump = bump_of(&change_facts_of(conn, &merged).await?);
    let sha = state.staging.map(|staging| staging.sha);
    let open = open_run(&mut *conn, at.product).await?;
    let mode = match open {
        Some(_) => None,
        None => release_mode(conn, at, now).await?,
    };
    let refusal = refusal_of(
        open.as_ref().map(|run| run.version.as_str()),
        mode,
        merged.len(),
        sha.as_deref(),
    );
    Ok(Some(ReleaseReady {
        sha: sha.unwrap_or_default(),
        tickets: merged
            .iter()
            .map(|ticket| TicketRef {
                record_id: ticket.record_id,
                number: ticket.number,
            })
            .collect(),
        merged,
        since: ready.since,
        proposal: Proposal {
            version: next_version(&tags.proposal, bump, &used),
            bump,
        },
        tags: tags.taken,
        refusal,
    }))
}
