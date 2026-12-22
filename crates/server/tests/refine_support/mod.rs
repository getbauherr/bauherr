#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use bauherr_core::decisions::Person;
use bauherr_core::events::RefineFrom;
use bauherr_core::refine::{AnswerInput, RefinementView, refinement_of};
use bauherr_server::engine::{Outside, Unwired};
use bauherr_server::refine::{Actor, RefineOutcome, TurnInput, answer_decision, refine_turn};
use bauherr_server::state::AppState;
use bauherr_server::store::events::{StoredEvent, read_events};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::ScriptedLlm;
use crate::engine_support::{Rig, Wiring};

pub const PAGE: &str = "<!doctype html><html><body><p>Export</p></body></html>";

/// The answer of a model that found little to say: `body` is merged over it.
pub fn reply(body: &Value) -> String {
    let mut base = json!({ "reply": "Noted.", "topics": [] });
    base.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    base.to_string()
}

pub fn ask() -> Value {
    json!({
        "status": "ask",
        "next": {
            "ref": "risk",
            "why": "Risk is a one-way door.",
            "question": "Ship to everyone?",
            "options": [{ "label": "Yes" }, { "label": "Behind a setting", "detail": "An extra switch." }],
            "recommended": 2,
        },
    })
}

pub struct Bed {
    pub rig: Rig,
}

impl Bed {
    pub async fn new(pool: PgPool) -> Self {
        Self::wired(pool, Wiring::Bare, Arc::new(Unwired)).await
    }

    pub async fn wired(pool: PgPool, wiring: Wiring, outside: Arc<dyn Outside>) -> Self {
        Self {
            rig: Rig::with(pool, wiring, outside).await,
        }
    }

    pub fn state(&self) -> &AppState {
        &self.rig.bench.app.state
    }

    pub fn pool(&self) -> &PgPool {
        self.rig.pool()
    }

    pub fn llm(&self) -> &ScriptedLlm {
        &self.rig.bench.app.llm
    }

    pub fn workspace(&self) -> i64 {
        self.rig.bench.world.workspace
    }

    pub fn owner(&self) -> Person {
        self.rig.owner()
    }

    pub fn actor<'a>(&self, person: &'a Person) -> Actor<'a> {
        Actor {
            person,
            workspace: self.workspace(),
        }
    }

    /// A Brief with one open question `d1` (options `a`, `b`) waiting for the owner.
    pub async fn brief(&self) -> i64 {
        self.rig.to_brief(true).await
    }

    pub async fn answer_input(&self, id: i64, option: &str) -> AnswerInput {
        AnswerInput {
            record_id: id,
            decision_id: "d1".to_owned(),
            option: Some(option.to_owned()),
            own: None,
            reference: None,
        }
    }

    pub async fn answer(&self, id: i64) -> RefineFrom {
        let input = self.answer_input(id, "b").await;
        let now = self.state().clock.now();
        answer_decision(self.pool(), &self.owner(), &input, now)
            .await
            .unwrap()
    }

    pub async fn turn(&self, id: i64, from: RefineFrom) -> RefineOutcome {
        let input = TurnInput {
            workspace: self.workspace(),
            record_id: id,
            from,
        };
        refine_turn(self.pool(), self.llm_dyn(), &input)
            .await
            .unwrap()
    }

    fn llm_dyn(&self) -> &dyn bauherr_server::state::Llm {
        self.state().llm.as_ref()
    }

    /// Answers `d1` and runs the turn with the model answering `body`.
    pub async fn refine(&self, id: i64, body: &Value) -> RefineOutcome {
        let from = self.answer(id).await;
        self.llm().answer(reply(body));
        self.turn(id, from).await
    }

    pub async fn events(&self, id: i64) -> Vec<StoredEvent> {
        read_events(self.pool(), id).await.unwrap()
    }

    pub async fn kinds(&self, id: i64) -> Vec<&'static str> {
        let events = self.events(id).await;
        events.iter().map(|e| e.event.kind().as_str()).collect()
    }

    pub async fn view(&self, id: i64) -> RefinementView {
        let events = self.events(id).await;
        let core: Vec<_> = events
            .iter()
            .map(|e| bauherr_core::intake::StoredEvent {
                id: e.id,
                created_at: e.created_at,
                event: e.event.clone(),
            })
            .collect();
        refinement_of(&core)
    }
}
