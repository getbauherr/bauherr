use bauherr_core::fold::fold;
use bauherr_core::lifecycle::gate::{GateFacts, GatePatch};
use bauherr_core::lifecycle::{Config, fold_options};
use bauherr_core::state::Checks;
use sqlx::{FromRow, PgConnection};

use super::{Outside, Result};
use crate::attachments::pairs::load_shots;
use crate::store::events::read_events;
use crate::store::records::StoredRecord;
use crate::store::runs::Run;

/// One check of a commit as the Mirror holds it; `status` is empty when the forge gave none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
}

#[derive(FromRow)]
struct CheckRow {
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
}

#[derive(FromRow)]
struct PullRow {
    id: i64,
    head_sha: Option<String>,
}

#[derive(FromRow)]
struct ProofRow {
    id: i64,
    exit_code: Option<i32>,
}

async fn checks_of(
    conn: &mut PgConnection,
    outside: &dyn Outside,
    pull: &PullRow,
    required: &[String],
) -> sqlx::Result<Checks> {
    let Some(sha) = &pull.head_sha else {
        return Ok(Checks::Pending);
    };
    if required.is_empty() {
        return Ok(Checks::None);
    }
    let rows: Vec<CheckRow> = sqlx::query_as(
        "SELECT name, status, conclusion FROM mirror_checks WHERE item_id = $1 AND sha = $2",
    )
    .bind(pull.id)
    .bind(sha)
    .fetch_all(conn)
    .await?;
    let checks: Vec<Check> = rows
        .into_iter()
        .map(|row| Check {
            name: row.name,
            status: row.status.unwrap_or_default(),
            conclusion: row.conclusion,
        })
        .collect();
    Ok(outside.checks_state(&checks, required))
}

/// What the gate checks a verify or review result of `run` against: who built, where the pull request
/// stands in the Mirror, its checks, the proofs of the record and its pictures.
pub async fn load_gate_facts(
    conn: &mut PgConnection,
    outside: &dyn Outside,
    stored: &StoredRecord,
    run: &Run,
    config: &Config,
) -> Result<GateFacts> {
    let events = read_events(&mut *conn, stored.id).await?;
    let state = fold(events.iter().map(|e| &e.event), fold_options(config));
    let build_claimed_by: Option<Option<String>> = sqlx::query_scalar(
        "SELECT leased_by FROM stage_runs
         WHERE record_id = $1 AND stage = 'build' AND status = 'submitted' ORDER BY id DESC LIMIT 1",
    )
    .bind(stored.id)
    .fetch_optional(&mut *conn)
    .await?;
    let pull: Option<PullRow> = match &state.patch {
        Some(patch) => {
            sqlx::query_as(
                "SELECT id, head_sha FROM mirror_items
                 WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'pr' AND gone_at IS NULL",
            )
            .bind(stored.workspace)
            .bind(&stored.record.source.repo)
            .bind(patch.pr)
            .fetch_optional(&mut *conn)
            .await?
        }
        None => None,
    };
    let checks = match &pull {
        Some(pull) => checks_of(conn, outside, pull, &config.required_check_names).await?,
        None => Checks::Pending,
    };
    let proofs: Vec<ProofRow> =
        sqlx::query_as("SELECT id, exit_code FROM proofs WHERE record_id = $1")
            .bind(stored.id)
            .fetch_all(&mut *conn)
            .await?;
    let failed = |proof: &&ProofRow| proof.exit_code.is_some_and(|code| code != 0);
    let screens = if stored.record.visible {
        outside.mockup_screens(conn, stored.id).await?
    } else {
        Vec::new()
    };
    Ok(GateFacts {
        build_claimed_by: build_claimed_by.flatten(),
        verify_held_by: run.leased_by.clone(),
        patch: state.patch.map(|patch| GatePatch {
            id: patch.id,
            head_sha: patch.head_sha,
        }),
        head_commit: pull.and_then(|pull| pull.head_sha),
        checks,
        proof_ids: proofs.iter().map(|proof| proof.id.to_string()).collect(),
        failed_proof_ids: proofs
            .iter()
            .filter(failed)
            .map(|proof| proof.id.to_string())
            .collect(),
        screens,
        shots: load_shots(conn, stored.id).await?,
    })
}
