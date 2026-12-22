use bauherr_core::events::Stage;
use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::gate::{gate, review_gate};
use bauherr_core::lifecycle::{Config, fold_options};
use bauherr_core::limits::{js_trim, utf16_prefix};
use bauherr_core::record::guard::PatchBy;
use bauherr_core::runs::errors::RunError;
use bauherr_core::stages::{
    ApplyContext, Effect, Problem, StageResult, apply, module_key, parse_result,
};
use serde_json::Value;
use sqlx::PgConnection;

use super::check::brief_check;
use super::{CoreTexts, Engine, EngineError, Result, append, lifecycle_config, load_gate_facts};
use crate::db;
use crate::runs::leases::{EXPIRY_REASON, Expired, authorize, expire, release};
use crate::store::StoreError;
use crate::store::events::read_events;
use crate::store::records::{PatchInput, StoredRecord, patch_record, read_record};
use crate::store::runs::{Finish, Run, finish_run, mark_refused, read_run};

/// How a submitted result was taken. `Retry` leaves the run claimed for one corrected result; `Failed` ended
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitResult {
    Accepted,
    Retry { problems: Vec<Problem> },
    Failed { problems: Vec<Problem> },
}

enum Written {
    Problems(Vec<Problem>),
    Effects(Vec<Effect>),
}

const INVALID_RESULT: &str = "invalid-result";
const FAIL_REASON_MAX: usize = 300;

async fn refuse(
    conn: &mut PgConnection,
    run: &Run,
    problems: Vec<Problem>,
    engine: &Engine,
) -> Result<SubmitResult> {
    if run.attempt == 0 {
        mark_refused(&mut *conn, run.id).await?;
        return Ok(SubmitResult::Retry { problems });
    }
    let error = serde_json::to_string(&problems).unwrap_or_default();
    finish_run(&mut *conn, run.id, Finish::Failed(&error), engine.now()).await?;
    let failed = AppEvent::RunFailed {
        stage: run.stage,
        run_id: run.id.to_string(),
        reason: INVALID_RESULT.to_owned(),
    };
    append(conn, run.record_id, failed, Actor::Factory, None).await?;
    Ok(SubmitResult::Failed { problems })
}

impl Engine {
    async fn gate_problems(
        &self,
        conn: &mut PgConnection,
        run: &Run,
        result: &StageResult,
        stored: &StoredRecord,
        config: &Config,
    ) -> Result<Vec<Problem>> {
        let outside = self.outside.as_ref();
        Ok(match result {
            StageResult::Brief(brief) => brief_check(conn, run, brief).await?,
            StageResult::Review(review) => {
                let facts = load_gate_facts(conn, outside, stored, run, config).await?;
                review_gate(review, &facts)
            }
            StageResult::Verify(verify) => {
                let facts = load_gate_facts(conn, outside, stored, run, config).await?;
                gate(verify, &stored.record, &facts)
            }
            StageResult::Intake(_) | StageResult::Build(_) => Vec::new(),
        })
    }

    async fn write(
        &self,
        conn: &mut PgConnection,
        run: &Run,
        result: &StageResult,
        config: &Config,
    ) -> Result<Written> {
        let stored = read_record(&mut *conn, run.record_id).await?;
        let problems = self
            .gate_problems(&mut *conn, run, result, &stored, config)
            .await?;
        if !problems.is_empty() {
            return Ok(Written::Problems(problems));
        }
        let events = read_events(&mut *conn, run.record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(config));
        let context = ApplyContext {
            config,
            state: &state,
            texts: &CoreTexts,
        };
        let refusal = |message: String| {
            Written::Problems(vec![Problem {
                path: String::new(),
                message,
            }])
        };
        let applied = match apply(&stored.record, result, run.id, &context) {
            Ok(applied) => applied,
            Err(error) if error.is_refusal() => return Ok(refusal(error.to_string())),
            Err(error) => return Err(StoreError::Record(error).into()),
        };
        let writes = module_key(run.stage, run.role).map(|key| key.module().writes);
        let input = PatchInput {
            expected_version: stored.version,
            writes: writes.unwrap_or_default().to_vec(),
            patch: applied.patch,
            by: PatchBy {
                stage: run.stage,
                run_id: run.id.to_string(),
            },
        };
        match patch_record(&mut *conn, run.record_id, input).await {
            Ok(_) => {}
            Err(StoreError::Record(error)) if error.is_refusal() => {
                return Ok(refusal(error.to_string()));
            }
            Err(error) => return Err(error.into()),
        }
        for event in applied.events {
            append(&mut *conn, run.record_id, event, Actor::Agent, None).await?;
        }
        Ok(Written::Effects(applied.effects))
    }

    async fn submit_locked(
        &self,
        conn: &mut PgConnection,
        run_id: i64,
        token: &str,
        raw: &Value,
    ) -> Result<(SubmitResult, Vec<Effect>)> {
        let run = authorize(&mut *conn, run_id, token).await?;
        let config = lifecycle_config(&mut *conn, run.record_id).await?;
        let events = read_events(&mut *conn, run.record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        if state.closed.is_some() || (state.stage == Stage::Done && run.stage != Stage::Done) {
            return Err(RunError::RecordClosed(format!(
                "Record {} is closed: stop working on run {}.",
                run.record_id, run.id
            ))
            .into());
        }
        let Some(key) = module_key(run.stage, run.role) else {
            return Err(RunError::ModuleMissing(format!(
                "No module is registered for stage {}: register one.",
                run.stage.as_str()
            ))
            .into());
        };
        let result = match parse_result(key, raw) {
            Ok(result) => result,
            Err(problems) => return Ok((refuse(conn, &run, problems, self).await?, Vec::new())),
        };
        match self.write(&mut *conn, &run, &result, &config).await? {
            Written::Problems(problems) => {
                Ok((refuse(conn, &run, problems, self).await?, Vec::new()))
            }
            Written::Effects(effects) => {
                let stored = serde_json::to_value(&result).unwrap_or_default();
                finish_run(conn, run.id, Finish::Submitted(&stored), self.now()).await?;
                Ok((SubmitResult::Accepted, effects))
            }
        }
    }

    /// Takes the result of a claimed run: read, checked, gated, written to the record, then the Ticket
    /// advances. A first refusal leaves the run claimed for one corrected result, the second fails it.
    pub async fn submit(&self, run_id: i64, token: &str, raw: &Value) -> Result<SubmitResult> {
        let run = read_run(&self.pool, run_id).await?;
        let (taken, effects) = db::with_record_lock(
            &self.pool,
            run.record_id,
            async |conn: &mut PgConnection| self.submit_locked(conn, run_id, token, raw).await,
        )
        .await?;
        if taken == SubmitResult::Accepted {
            self.run_effects(run.record_id, &effects).await?;
        }
        if !matches!(taken, SubmitResult::Retry { .. }) {
            self.advance(run.record_id).await?;
        }
        Ok(taken)
    }

    /// The agent gives its run back; with `need` the Ticket parks on what the agent is missing and asks the
    /// owner.
    pub async fn release_run(&self, run_id: i64, token: &str, need: Option<&str>) -> Result<()> {
        if let Some(need) = need {
            return self.park_on_need(run_id, token, need).await;
        }
        let run = db::transaction(&self.pool, async |conn: &mut PgConnection| {
            let run = release(&mut *conn, run_id, token, self.now()).await?;
            let released = AppEvent::RunReleased {
                stage: run.stage,
                run_id: run.id.to_string(),
            };
            append(conn, run.record_id, released, Actor::Factory, None).await?;
            Ok::<_, EngineError>(run)
        })
        .await?;
        self.advance(run.record_id).await
    }

    /// The agent's run failed for `reason`, cut to 300 characters.
    pub async fn fail_run(&self, run_id: i64, token: &str, reason: &str) -> Result<()> {
        let run = read_run(&self.pool, run_id).await?;
        let text = match utf16_prefix(js_trim(reason), FAIL_REASON_MAX) {
            "" => "the run failed",
            text => text,
        };
        db::with_record_lock(
            &self.pool,
            run.record_id,
            async |conn: &mut PgConnection| {
                let current = authorize(&mut *conn, run_id, token).await?;
                finish_run(&mut *conn, run_id, Finish::Failed(text), self.now()).await?;
                let failed = AppEvent::RunFailed {
                    stage: current.stage,
                    run_id: run_id.to_string(),
                    reason: text.to_owned(),
                };
                append(conn, current.record_id, failed, Actor::Factory, None).await
            },
        )
        .await?;
        self.advance(run.record_id).await
    }

    /// Ends every run whose lease ran out, logs `run.expired` for each in the same transaction, then advances
    /// each record once.
    pub async fn expire_runs(&self) -> Result<Vec<Expired>> {
        let expired = db::transaction(&self.pool, async |conn: &mut PgConnection| {
            let expired = expire(&mut *conn, self.now()).await?;
            for run in &expired {
                let event = AppEvent::RunExpired {
                    stage: run.stage,
                    run_id: run.run_id.to_string(),
                    reason: EXPIRY_REASON.to_owned(),
                };
                append(&mut *conn, run.record_id, event, Actor::Factory, None).await?;
            }
            Ok::<_, EngineError>(expired)
        })
        .await?;
        let mut advanced = Vec::new();
        for run in &expired {
            if !advanced.contains(&run.record_id) {
                advanced.push(run.record_id);
                self.advance(run.record_id).await?;
            }
        }
        Ok(expired)
    }
}
