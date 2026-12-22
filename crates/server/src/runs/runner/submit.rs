//! How a run of the Runner ends: its proofs stored, its result completed with the facts of the checkout and
//! handed to the engine, or its failure recorded.

use bauherr_core::fold::fold;
use bauherr_core::lifecycle::fold_options;
use bauherr_core::text::pull::{pull_description, pull_title};
use bauherr_forge::NewPullRequest;
use bauherr_runner::{Lease, Problem, Proof, ProofKind, Result, Sealed, Verdict};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use super::{RunnerServer, engine_error, server_error};
use crate::db;
use crate::engine::{SubmitResult, lifecycle_config};
use crate::forge_io::limits::{hold_for_record_outage, is_git_outage};
use crate::forge_io::writer::Target;
use crate::store::events::read_events;
use crate::store::records::{StoredRecord, read_record};
use crate::store::runs::Run;

/// How every failure of a git command of the Runner starts.
const GIT_FAILURE: &str = "git ";

async fn insert_proof(conn: &mut PgConnection, record_id: i64, proof: &Proof) -> sqlx::Result<i64> {
    let kind = match proof.kind {
        ProofKind::Output => "output",
        ProofKind::Link => "link",
    };
    sqlx::query_scalar(
        "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, body, url, exit_code)
         SELECT workspace_id, id, $2, $3, 'runner', $4, $5, $6, $7 FROM records WHERE id = $1
         RETURNING id",
    )
    .bind(record_id)
    .bind(&proof.criterion)
    .bind(kind)
    .bind(&proof.sha)
    .bind(&proof.body)
    .bind(&proof.url)
    .bind(proof.exit_code)
    .fetch_one(conn)
    .await
}

/// The pull request of the record's repository whose head is `branch`, when the Mirror has one.
async fn pull_on(pool: &sqlx::PgPool, stored: &StoredRecord, branch: &str) -> Result<Option<i64>> {
    let number: Option<i32> = sqlx::query_scalar(
        "SELECT number FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND kind = 'pr' AND head_ref = $3
         ORDER BY number DESC LIMIT 1",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .bind(branch)
    .fetch_optional(pool)
    .await
    .map_err(server_error)?;
    Ok(number.map(i64::from))
}

async fn issue_item(pool: &sqlx::PgPool, stored: &StoredRecord) -> Result<i64> {
    let source = &stored.record.source;
    let item: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM mirror_items
         WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'issue'",
    )
    .bind(stored.workspace)
    .bind(&source.repo)
    .bind(source.number)
    .fetch_optional(pool)
    .await
    .map_err(server_error)?;
    item.ok_or_else(|| {
        server_error(format!(
            "Issue {}#{} is not in the mirror yet: wait for the next sync.",
            source.repo, source.number
        ))
    })
}

impl RunnerServer {
    pub(super) async fn store_proofs(&self, lease: &Lease, proofs: &[Proof]) -> Result<Vec<i64>> {
        let run = {
            let mut conn = self.conn().await?;
            self.authorized(&mut conn, lease).await?
        };
        db::transaction(&self.state.pool, async |conn: &mut PgConnection| {
            let mut ids = Vec::with_capacity(proofs.len());
            for proof in proofs {
                ids.push(insert_proof(conn, run.record_id, proof).await?);
            }
            Ok::<_, sqlx::Error>(ids)
        })
        .await
        .map_err(server_error)
    }

    /// The pull request of a pushed Build: the one it was sent back to, the one an earlier submit of this
    /// run opened, or a new one from the run's branch onto the default branch.
    async fn pull_of(&self, run: &Run) -> Result<i64> {
        let pool = &self.state.pool;
        let stored = read_record(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let config = lifecycle_config(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let events = read_events(pool, run.record_id)
            .await
            .map_err(server_error)?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        if let Some(patch) = state.patch {
            return Ok(patch.pr);
        }
        let branch = format!("bauherr/{}-{}", stored.record.source.number, run.id);
        if let Some(open) = pull_on(pool, &stored, &branch).await? {
            return Ok(open);
        }
        let target = Target {
            record_id: stored.id,
            item_id: issue_item(pool, &stored).await?,
        };
        let source = self.source_of(run.record_id).await?;
        let new = NewPullRequest {
            title: pull_title(&stored.record),
            body: pull_description(&stored.record),
            head: branch,
            base: self.default_branch(run.record_id, &source).await?,
        };
        match self.writer.open_pull_request(target, new).await {
            Ok(pull) => Ok(pull.number),
            Err(error) => Err(self.write_error(run.record_id, error).await),
        }
    }

    async fn facts(&self, lease: &Lease, sealed: &Sealed) -> Result<Map<String, Value>> {
        let mut facts = Map::new();
        if sealed.pushed {
            let run = {
                let mut conn = self.conn().await?;
                self.authorized(&mut conn, lease).await?
            };
            facts.insert("pr".to_owned(), json!(self.pull_of(&run).await?));
        }
        facts.insert("headSha".to_owned(), json!(sealed.head_sha));
        facts.insert("patchId".to_owned(), json!(sealed.patch_id));
        Ok(facts)
    }

    pub(super) async fn result(
        &self,
        lease: &Lease,
        result: Value,
        sealed: Option<&Sealed>,
    ) -> Result<Verdict> {
        let mut raw = match result {
            Value::Object(raw) => raw,
            _ => Map::new(),
        };
        if let Some(sealed) = sealed {
            raw.extend(self.facts(lease, sealed).await?);
        }
        let taken = self
            .engine
            .submit(lease.run_id, &lease.token, &Value::Object(raw))
            .await
            .map_err(engine_error)?;
        Ok(match taken {
            SubmitResult::Accepted => Verdict::Accepted,
            SubmitResult::Retry { problems } => Verdict::Refused(
                problems
                    .into_iter()
                    .map(|problem| Problem {
                        path: problem.path,
                        message: problem.message,
                    })
                    .collect(),
            ),
            SubmitResult::Failed { .. } => Verdict::Failed,
        })
    }

    /// Fails the run for `reason`. A git command that failed because the forge did not answer puts the
    /// Connection on hold and gives the run back instead.
    pub(super) async fn failed(&self, lease: &Lease, reason: &str) -> Result<Verdict> {
        if reason.starts_with(GIT_FAILURE) && is_git_outage(reason) {
            let held = {
                let mut conn = self.conn().await?;
                let run = self.authorized(&mut conn, lease).await?;
                hold_for_record_outage(&mut conn, run.record_id, self.now()).await
            };
            if held.map_err(server_error)?.is_some() {
                self.engine
                    .release_run(lease.run_id, &lease.token, None)
                    .await
                    .map_err(engine_error)?;
                return Ok(Verdict::Failed);
            }
        }
        self.engine
            .fail_run(lease.run_id, &lease.token, reason)
            .await
            .map_err(engine_error)?;
        Ok(Verdict::Failed)
    }
}
