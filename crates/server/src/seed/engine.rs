//! Tickets driven through their stages by the real engine, with the result of each stage written by hand.
//! No forge is written to and every merge succeeds.

use std::sync::Arc;

use anyhow::{Context, bail};
use async_trait::async_trait;
use bauherr_core::decisions::Person;
use bauherr_core::events::{Actor, AppEvent, ApprovedBy, Stage};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{Role, fold_options};
use bauherr_core::record::guard::{PatchBy, RecordPatch};
use bauherr_core::record::schema::{
    Adopted, Criterion, CriterionStatus, Decision, DecisionOption, Door, RecordSource, RecordType,
    Risk, SourceForge, VerifyBy, VerifyKind,
};
use bauherr_core::runs::steps::StepInput;
use serde_json::json;

use super::db::Db;
use crate::clock::{Clock, SystemClock};
use crate::engine::{self, Engine, Unwired, lifecycle_config};
use crate::forge_io::connect::Connector;
use crate::runs::leases::{self, ClaimInput, Claimed, Heartbeat};
use crate::state::{Merge, MergeError, MergeTarget};
use crate::store::events::{NewEvent, append_event, read_events};
use crate::store::records::{
    NewRecord, PatchInput, StoredRecord, create_record, patch_record, read_record, set_rank,
};
use crate::store::runs::{Finish, finish_run};

struct SeedMerge;

#[async_trait]
impl Merge for SeedMerge {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        Ok(format!("sha-{}", target.pr))
    }
}

/// What a run of one stage hands in.
pub(super) enum Work {
    Accept,
    Brief {
        goal: &'static str,
        open: bool,
    },
    Build(u32),
    Review {
        patch: String,
        head: String,
    },
    Verify {
        patch: String,
        head: String,
        passed: bool,
    },
}

impl Work {
    pub fn review(n: u32) -> Self {
        Self::Review {
            patch: format!("p{n}"),
            head: format!("h{n}"),
        }
    }

    pub fn verify(n: u32, passed: bool) -> Self {
        Self::Verify {
            patch: format!("p{n}"),
            head: format!("h{n}"),
            passed,
        }
    }
}

pub(super) fn criterion(n: u32, text: &str, kind: VerifyKind, how: &str) -> Criterion {
    Criterion {
        id: format!("c{n}"),
        text: text.to_owned(),
        verify: VerifyBy {
            kind,
            how: how.to_owned(),
        },
        status: CriterionStatus::Open,
        proof: Vec::new(),
    }
}

pub(super) fn option(id: &str, label: &str, preview: Option<&str>) -> DecisionOption {
    DecisionOption {
        id: id.to_owned(),
        label: label.to_owned(),
        preview: preview.map(str::to_owned),
    }
}

pub(super) fn decision(
    id: &str,
    question: &str,
    options: Vec<DecisionOption>,
    recommended: &str,
) -> Decision {
    Decision {
        id: id.to_owned(),
        question: question.to_owned(),
        options,
        recommended: recommended.to_owned(),
        answer: None,
        text: None,
        part: None,
        why: None,
        by: None,
        at: None,
    }
}

pub(super) fn risk(door: Door, areas: &[&str], rollback: &str) -> Risk {
    Risk {
        door,
        areas: areas.iter().map(|&a| a.to_owned()).collect(),
        rollback: rollback.to_owned(),
    }
}

pub(super) fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&line| line.to_owned()).collect()
}

/// The Tickets of one Product, numbered from 1001.
pub(super) struct Rig<'a> {
    pub db: &'a Db,
    pub engine: Engine,
    pub workspace: i64,
    pub product: i64,
    fresh: i64,
}

impl<'a> Rig<'a> {
    pub fn new(db: &'a Db, workspace: i64, product: i64) -> Self {
        let engine = Engine::over(
            db.pool.clone(),
            Arc::new(SystemClock),
            Arc::new(Connector::new(db.pool.clone(), db.keys.clone())),
            Arc::new(SeedMerge),
            None,
            Arc::new(Unwired),
        );
        Self {
            db,
            engine,
            workspace,
            product,
            fresh: 0,
        }
    }

    pub async fn create(
        &self,
        repo: &str,
        number: i64,
        kind: RecordType,
        adopted: Option<i64>,
    ) -> anyhow::Result<StoredRecord> {
        let new = NewRecord {
            workspace: self.workspace,
            product: self.product,
            source: RecordSource {
                forge: SourceForge::Github,
                repo: repo.to_owned(),
                number,
                reporter: "jo".to_owned(),
                reporter_role: None,
                external: false,
                backlog: false,
                adopted: adopted.map(|pr| Adopted { pr }),
                readiness: None,
                alert: None,
            },
            kind,
        };
        let mut conn = self.db.pool.acquire().await?;
        Ok(create_record(&mut conn, &new).await?)
    }

    pub async fn fresh(&mut self) -> anyhow::Result<i64> {
        self.fresh += 1;
        let number = 1000 + self.fresh;
        Ok(self
            .create("acme/app", number, RecordType::Bug, None)
            .await?
            .id)
    }

    pub async fn record(&self, id: i64) -> anyhow::Result<StoredRecord> {
        Ok(read_record(&self.db.pool, id).await?)
    }

    pub async fn number(&self, id: i64) -> anyhow::Result<i64> {
        Ok(self.record(id).await?.record.source.number)
    }

    pub async fn append(&self, id: i64, event: AppEvent, actor: Actor) -> anyhow::Result<()> {
        let new = NewEvent {
            event,
            actor,
            actor_id: None,
        };
        append_event(&self.db.pool, id, &new).await?;
        Ok(())
    }

    pub async fn advance(&self, id: i64) -> anyhow::Result<()> {
        Ok(self.engine.advance(id).await?)
    }

    /// Claims the queued run of this Ticket, ahead of every other.
    pub async fn claim(&self, id: i64, role: Role, by: &str) -> anyhow::Result<Claimed> {
        set_rank(&self.db.pool, id, -1000.0).await?;
        let input = ClaimInput {
            workspace: self.workspace,
            role,
            by,
            now: SystemClock.now(),
            client_session: None,
            executor: None,
        };
        let claimed = leases::claim(&self.db.pool, &input).await?;
        set_rank(&self.db.pool, id, 0.0).await?;
        match claimed {
            Some(claimed) if claimed.run.record_id == id => Ok(claimed),
            _ => bail!("no {} run is queued for record {id}", role.as_str()),
        }
    }

    pub async fn step(
        &self,
        claimed: &Claimed,
        step: &str,
        ago: chrono::Duration,
    ) -> anyhow::Result<()> {
        let step = StepInput::Text(step.to_owned());
        let beat = Heartbeat {
            now: SystemClock.now() - ago,
            step: Some(&step),
            criteria: None,
        };
        let mut conn = self.db.pool.acquire().await?;
        leases::heartbeat(&mut conn, claimed.run.id, claimed.token.expose(), beat).await?;
        Ok(())
    }

    pub async fn edit(&self, id: i64, stage: Stage, patch: RecordPatch) -> anyhow::Result<()> {
        let input = PatchInput {
            expected_version: self.record(id).await?.version,
            writes: patch.fields(),
            patch,
            by: PatchBy {
                stage,
                run_id: "seed".to_owned(),
            },
        };
        let mut conn = self.db.pool.acquire().await?;
        patch_record(&mut conn, id, input).await?;
        Ok(())
    }

    async fn queued_role(&self, id: i64) -> anyhow::Result<Option<String>> {
        let role = sqlx::query_scalar(
            "SELECT role FROM stage_runs WHERE record_id = $1 AND status = 'queued'",
        )
        .bind(id)
        .fetch_optional(&self.db.pool)
        .await?;
        Ok(role)
    }

    /// Hands in the result of the queued run. A verify result first passes a queued review.
    pub async fn work(&self, id: i64, work: Work) -> anyhow::Result<()> {
        if let Work::Verify { patch, head, .. } = &work
            && self.queued_role(id).await?.as_deref() == Some("reviewer")
        {
            let review = Work::Review {
                patch: patch.clone(),
                head: head.clone(),
            };
            self.hand_in(id, review).await?;
        }
        self.hand_in(id, work).await
    }

    async fn hand_in(&self, id: i64, work: Work) -> anyhow::Result<()> {
        let role = match work {
            Work::Review { .. } => Role::Reviewer,
            Work::Verify { .. } => Role::Verifier,
            _ => Role::Builder,
        };
        let run = self.claim(id, role, "executor").await?.run;
        let run_id = run.id.to_string();
        let mut patch = RecordPatch::default();
        let (stage, result, event) = match work {
            Work::Accept => (
                Stage::Intake,
                json!({ "verdict": "accept" }),
                AppEvent::IntakeAccepted {},
            ),
            Work::Brief { goal, open } => {
                patch.goal = Some(goal.to_owned());
                patch.criteria = Some(
                    (1..=3)
                        .map(|n| {
                            criterion(n, &format!("criterion {n}"), VerifyKind::Test, "a test")
                        })
                        .collect(),
                );
                patch.risk = Some(Some(risk(Door::TwoWay, &[], "revert")));
                let ab = vec![option("a", "A", None), option("b", "B", None)];
                patch.decisions = Some(if open {
                    vec![decision("d1", "question 1", ab, "a")]
                } else {
                    Vec::new()
                });
                let result = json!({ "goal": goal, "open": open });
                (Stage::Brief, result, AppEvent::BriefSubmitted { run_id })
            }
            Work::Build(n) => {
                patch.handoff = Some(format!("built p{n}"));
                let result =
                    json!({ "patchId": format!("p{n}"), "headSha": format!("h{n}"), "pr": n });
                let event = AppEvent::BuildSubmitted {
                    run_id,
                    patch_id: format!("p{n}"),
                    head_sha: format!("h{n}"),
                    pr: i64::from(n),
                };
                (Stage::Build, result, event)
            }
            Work::Review {
                patch: patch_id,
                head,
            } => {
                let result = json!({ "patchId": patch_id, "headSha": head });
                let event = AppEvent::ReviewSubmitted {
                    run_id,
                    patch_id,
                    head_sha: head,
                    findings: 0,
                };
                (Stage::Verify, result, event)
            }
            Work::Verify {
                patch: patch_id,
                head,
                passed,
            } => {
                patch.handoff = Some(format!("verified {patch_id}"));
                let result = json!({ "passed": passed, "patchId": patch_id, "headSha": head });
                let event = if passed {
                    AppEvent::VerifyPassed {
                        run_id,
                        patch_id,
                        head_sha: head,
                    }
                } else {
                    AppEvent::VerifyChanges { run_id, patch_id }
                };
                (Stage::Verify, result, event)
            }
        };
        finish_run(
            &self.db.pool,
            run.id,
            Finish::Submitted(&result),
            SystemClock.now(),
        )
        .await?;
        if !patch.fields().is_empty() {
            self.edit(id, stage, patch).await?;
        }
        self.append(id, event, Actor::Agent).await?;
        self.advance(id).await
    }

    /// A new Ticket whose intake run is queued.
    pub async fn begin(&mut self) -> anyhow::Result<i64> {
        let id = self.fresh().await?;
        self.advance(id).await?;
        Ok(id)
    }

    /// A Ticket with a written Brief: it waits for the owner when `open`, else it is approved and builds.
    pub async fn to_brief(&mut self, open: bool) -> anyhow::Result<i64> {
        let id = self.begin().await?;
        self.work(id, Work::Accept).await?;
        self.work(
            id,
            Work::Brief {
                goal: "Fix it",
                open,
            },
        )
        .await?;
        Ok(id)
    }

    pub async fn checks(&self, id: i64) -> anyhow::Result<()> {
        let config = lifecycle_config(&self.db.pool, id).await?;
        let events = read_events(&self.db.pool, id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        let patch_id = state.patch.context("no patch to check")?.id;
        let event = AppEvent::ChecksFinished {
            patch_id,
            passed: true,
        };
        self.append(id, event, Actor::Factory).await?;
        self.advance(id).await
    }

    /// Builds pull request `n` and lets its checks pass.
    pub async fn patch(&self, id: i64, n: u32) -> anyhow::Result<()> {
        self.work(id, Work::Build(n)).await?;
        self.checks(id).await
    }

    /// The owner accepts the result card.
    pub async fn accept(&self, id: i64) -> anyhow::Result<()> {
        let card = self.record(id).await?.card.context("no card to accept")?;
        let owner = Person {
            id: "u7".to_owned(),
            role: "bauherr".to_owned(),
            workspace_ids: vec![self.workspace],
            name: None,
        };
        let decision = engine::Decision {
            ask: "result".to_owned(),
            choice: "accept".to_owned(),
            seq: card.seq,
            ..engine::Decision::default()
        };
        Ok(self.engine.decide(id, &owner, &decision).await?)
    }

    /// The intake run asked the reporter and the question went to the forge.
    pub async fn asked(&self, id: i64, round: i64) -> anyhow::Result<()> {
        let run = self.claim(id, Role::Builder, "x").await?.run;
        finish_run(
            &self.db.pool,
            run.id,
            Finish::Submitted(&json!({})),
            SystemClock.now(),
        )
        .await?;
        self.append(id, AppEvent::IntakeAsked { round }, Actor::Agent)
            .await?;
        let done = AppEvent::ForgeWriteDone {
            kind: bauherr_core::events::WriteKind::Question,
            target: bauherr_core::events::Target {
                repo: "acme/app".to_owned(),
                number: 1,
            },
        };
        self.append(id, done, Actor::Factory).await?;
        self.advance(id).await
    }

    pub async fn approve_brief(&self, id: i64) -> anyhow::Result<()> {
        self.append(
            id,
            AppEvent::BriefApproved {
                by: ApprovedBy::Rule,
            },
            Actor::Factory,
        )
        .await
    }

    /// Lists the Workspace's agent sessions as connected.
    pub async fn connect_sessions(&self, roles: &[Role]) -> anyhow::Result<()> {
        for role in roles {
            sqlx::query(
                "INSERT INTO agent_sessions (workspace_id, public_id, role, connected_at, last_seen_at)
                 VALUES ($1, $2, $3, now(), now())",
            )
            .bind(self.workspace)
            .bind(format!("seed-{}-{}", self.workspace, role.as_str()))
            .bind(role.as_str())
            .execute(&self.db.pool)
            .await?;
        }
        Ok(())
    }
}
