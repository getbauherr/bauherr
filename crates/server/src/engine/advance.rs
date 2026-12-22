use bauherr_core::events::{Actor, AppEvent, Stage};
use bauherr_core::fingerprint::fingerprint;
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::auto_accept::ResultGate;
use bauherr_core::lifecycle::{CardKind, Config, Role, Step, WaitOn, fold_options, next};
use bauherr_core::stages::Effect;
use bauherr_core::state::{BriefState, Card, State};
use serde_json::json;
use sqlx::PgConnection;

use super::{Engine, EngineError, MAX_ADVANCE_STEPS, Result, append, lifecycle_config};
use crate::db;
use crate::forge_io::limits::hold_of_record;
use crate::forge_io::writer::stacked_on_record;
use crate::relations::blockers::{blocked_by_record, blockers_of};
use crate::relations::keep::create_kept;
use crate::relations::parts::waiting_epics_of;
use crate::runs::leases::{Enqueued, NewRun, enqueue, release_live};
use crate::store::events::read_events;
use crate::store::records::{
    StoredRecord, WaitingOn, raised, read_record, set_card, set_parked, set_projection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Repeat,
    Stop,
}

/// One step of an advance: the record and its folded state as read at the start of the step.
pub(super) struct Ctx<'a> {
    pub engine: &'a Engine,
    pub stored: StoredRecord,
    pub state: State,
    pub seq: u32,
}

const fn waiting(on: WaitOn) -> WaitingOn {
    match on {
        WaitOn::Reporter => WaitingOn::Reporter,
        WaitOn::Run | WaitOn::Checks | WaitOn::Deploy => WaitingOn::Agents,
        WaitOn::Owner => WaitingOn::Owner,
        WaitOn::Author => WaitingOn::Author,
        WaitOn::Nobody => WaitingOn::Nobody,
    }
}

impl Ctx<'_> {
    pub(super) fn id(&self) -> i64 {
        self.stored.id
    }

    fn holding(&self, on: WaitingOn) -> WaitingOn {
        if self.state.stage == Stage::Done {
            WaitingOn::Nobody
        } else {
            on
        }
    }

    pub(super) async fn append(&self, event: AppEvent) -> Result<()> {
        append(&self.engine.pool, self.id(), event, Actor::Factory, None).await
    }

    pub(super) async fn park(&self, reason: Option<&str>) -> Result<()> {
        Ok(set_parked(&self.engine.pool, self.id(), reason).await?)
    }

    pub(super) async fn unpark(&self) -> Result<()> {
        if self.stored.parked.is_some() {
            self.park(None).await?;
        }
        Ok(())
    }

    pub(super) async fn project(
        &self,
        waiting_on: WaitingOn,
        card: Option<Card>,
        stage: Stage,
    ) -> Result<()> {
        let (engine, id) = (self.engine, self.id());
        set_projection(&engine.pool, id, stage, waiting_on).await?;
        let started = self.state.brief == BriefState::Approved || self.state.returned;
        if stage != self.stored.stage && started {
            engine.run_effects(id, &[Effect::Status]).await?;
        }
        let card = raised(self.stored.card.as_ref(), card, self.seq);
        set_card(&engine.pool, id, card.as_ref()).await?;
        Ok(())
    }

    async fn start_refusal(&self, stage: Stage) -> Result<Option<String>> {
        let engine = self.engine;
        let mut conn = engine.conn().await?;
        if let Some(hold) = hold_of_record(&mut conn, self.id(), engine.now()).await? {
            return Ok(Some(hold.message));
        }
        let outside = &engine.outside;
        Ok(outside
            .start_refusal(&mut conn, &self.stored, stage)
            .await?)
    }

    async fn run_step(&self, stage: Stage, role: Role) -> Result<Outcome> {
        let (engine, id) = (self.engine, self.id());
        let print = fingerprint(&json!({
            "stage": stage,
            "version": self.stored.version,
            "note": self.state.note,
        }));
        if let Some(reason) = self.start_refusal(stage).await? {
            self.park(Some(&reason)).await?;
            self.project(WaitingOn::Nobody, None, stage).await?;
            return Ok(Outcome::Stop);
        }
        if stage == Stage::Verify && role == Role::Reviewer && self.bring_up(false, false).await? {
            return Ok(Outcome::Repeat);
        }
        self.unpark().await?;
        let new = NewRun {
            stage,
            role,
            fingerprint: &print,
        };
        let queued = {
            let mut conn = engine.conn().await?;
            enqueue(&mut conn, id, &new).await?
        };
        if let Enqueued::Created(run) = queued {
            let started = AppEvent::RunStarted {
                stage,
                run_id: run.id.to_string(),
                fingerprint: print,
            };
            self.append(started).await?;
        }
        self.project(self.holding(WaitingOn::Agents), None, stage)
            .await?;
        Ok(Outcome::Stop)
    }

    async fn result_gate(&self) -> Result<Option<Outcome>> {
        match self.engine.gate_result(&self.stored, &self.state).await? {
            ResultGate::Accepted => Ok(Some(Outcome::Repeat)),
            ResultGate::Raise => {
                self.unpark().await?;
                Ok(None)
            }
            ResultGate::Parts { reason } => {
                self.park(Some(&reason)).await?;
                self.project(WaitingOn::Nobody, None, self.state.stage)
                    .await?;
                Ok(Some(Outcome::Stop))
            }
        }
    }

    async fn card_step(&mut self, card: Card) -> Result<Outcome> {
        if card.card == CardKind::Result
            && let Some(gated) = self.result_gate().await?
        {
            return Ok(gated);
        }
        if card.card == CardKind::Question {
            let asked = AppEvent::QuestionAsked {
                reason: card.reason.clone(),
                options: card.options.clone(),
                text: card.text.clone(),
                suggestion: None,
            };
            self.append(asked).await?;
            self.seq += 1;
        }
        self.project(WaitingOn::Owner, Some(card), self.state.stage)
            .await?;
        Ok(Outcome::Stop)
    }

    async fn emit(&self, event: AppEvent) -> Result<Outcome> {
        let approved = matches!(event, AppEvent::BriefApproved { .. });
        self.append(event).await?;
        let engine = self.engine;
        if let (true, Some(writer)) = (approved, &engine.forge) {
            let relations = &self.stored.record.relations;
            create_kept(writer, &engine.pool, self.id(), relations).await?;
        }
        Ok(Outcome::Repeat)
    }

    async fn done(&self) -> Result<Outcome> {
        let engine = self.engine;
        let ended = release_live(&engine.pool, self.id(), engine.now(), None).await?;
        let live = self.state.run.as_ref().map(|run| run.run_id.as_str());
        for run in ended {
            let run_id = run.id.to_string();
            if live == Some(run_id.as_str()) {
                let stage = run.stage;
                self.append(AppEvent::RunReleased { stage, run_id }).await?;
            }
        }
        self.project(WaitingOn::Nobody, None, self.state.stage)
            .await?;
        Ok(Outcome::Stop)
    }

    async fn handle(&mut self, step: Step) -> Result<Outcome> {
        match step {
            Step::Run { stage, role } => self.run_step(stage, role).await,
            Step::Card {
                card,
                reason,
                options,
                text,
            } => {
                let card = Card {
                    card,
                    reason,
                    options,
                    text,
                    suggestion: None,
                };
                self.card_step(card).await
            }
            Step::Emit { event } => self.emit(*event).await,
            Step::Merge => self.merge_step().await,
            Step::Wait { on } => {
                let card = (on == WaitOn::Owner)
                    .then(|| self.state.card.clone())
                    .flatten();
                self.project(self.holding(waiting(on)), card, self.state.stage)
                    .await?;
                Ok(Outcome::Stop)
            }
            Step::Done => self.done().await,
        }
    }
}

impl Engine {
    async fn step(&self, record_id: i64, config: &Config) -> Result<(Outcome, bool)> {
        let stored = read_record(&self.pool, record_id).await?;
        let events = read_events(&self.pool, record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(config));
        let blockers = {
            let mut conn = self.conn().await?;
            blockers_of(&mut conn, &stored).await?
        };
        let step = next(&stored.record, &state, config, &blockers);
        let finished = state.merged || state.closed.is_some();
        let mut ctx = Ctx {
            engine: self,
            stored,
            state,
            seq: u32::try_from(events.len()).unwrap_or(u32::MAX),
        };
        Ok((ctx.handle(step).await?, finished))
    }

    /// Whether the record ended merged or closed, so that the Tickets waiting for it may move.
    async fn advance_one(&self, record_id: i64) -> Result<bool> {
        db::with_record_lock(&self.pool, record_id, async |_: &mut PgConnection| {
            let config = lifecycle_config(&self.pool, record_id).await?;
            for _ in 0..MAX_ADVANCE_STEPS {
                let (outcome, finished) = self.step(record_id, &config).await?;
                if outcome == Outcome::Stop {
                    return Ok::<_, EngineError>(finished);
                }
            }
            Ok(false)
        })
        .await
    }

    async fn waiting_for(&self, record_id: i64) -> Result<Vec<i64>> {
        let stored = read_record(&self.pool, record_id).await?;
        let mut waiting = blocked_by_record(&self.pool, &stored).await?;
        waiting.extend(stacked_on_record(&self.pool, &stored).await?);
        waiting.extend(waiting_epics_of(&self.pool, record_id).await?);
        let mut distinct = Vec::with_capacity(waiting.len());
        for id in waiting {
            if !distinct.contains(&id) {
                distinct.push(id);
            }
        }
        Ok(distinct)
    }

    /// Takes the next steps of the record until it waits for someone, at most `MAX_ADVANCE_STEPS`. One
    /// advance works on a record at a time; a second one waits and starts from what the first left. When the
    /// record ends merged or closed, the Tickets it blocked, the ones stacked on it and its epics advance too.
    pub async fn advance(&self, record_id: i64) -> Result<()> {
        let mut todo = vec![record_id];
        while let Some(id) = todo.pop() {
            if self.advance_one(id).await? {
                todo.extend(self.waiting_for(id).await?.into_iter().rev());
            }
        }
        Ok(())
    }
}
