use bauherr_core::decisions::{BACK_TO_BRIEF, DROP_CRITERIA, dropped_of};
use bauherr_core::events::{Actor, AppEvent, Stage, SuggestedChoice, Suggestion};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{can_go_back, fold_options};
use bauherr_core::state::State;
use sqlx::PgConnection;

use super::{Engine, EngineError, Result, append, lifecycle_config};
use crate::db;
use crate::runs::leases::release;
use crate::store::events::read_events;
use crate::store::records::read_record;
use crate::store::runs::read_run;

/// What an agent asks the owner in the middle of a run. A `suggestion` puts a ready action on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentQuestion {
    pub text: String,
    pub options: Vec<String>,
    pub suggestion: Option<Suggestion>,
}

pub const PARKED_OPTIONS: [&str; 2] = ["resume", "discard"];

fn refused<T>(message: String) -> Result<T> {
    Err(EngineError::SuggestionRefused(message))
}

fn assert_stage(suggestion: &Suggestion, state: &State) -> Result<()> {
    let choice = suggestion.choice;
    if choice != SuggestedChoice::DropCriteria && suggestion.criteria.is_some() {
        return refused(format!(
            "Only {DROP_CRITERIA} names criteria: leave criteria out of {}.",
            choice.as_str()
        ));
    }
    if choice == SuggestedChoice::BackToBrief {
        if can_go_back(state) {
            return Ok(());
        }
        return refused(format!(
            "{BACK_TO_BRIEF} is not possible at this stage: suggest another action or ask in plain options."
        ));
    }
    if state.stage == Stage::Verify && state.patch.is_some() {
        return Ok(());
    }
    refused(format!(
        "{} is only possible in Verify with a pull request: suggest another action.",
        choice.as_str()
    ))
}

impl Engine {
    async fn raise(&self, run_id: i64, token: &str, asked: AppEvent) -> Result<()> {
        let run = read_run(&self.pool, run_id).await?;
        db::with_record_lock(
            &self.pool,
            run.record_id,
            async |conn: &mut PgConnection| {
                release(&mut *conn, run_id, token, self.now()).await?;
                append(&mut *conn, run.record_id, asked, Actor::Agent, None).await?;
                let released = AppEvent::RunReleased {
                    stage: run.stage,
                    run_id: run.id.to_string(),
                };
                append(conn, run.record_id, released, Actor::Factory, None).await
            },
        )
        .await?;
        self.advance(run.record_id).await
    }

    async fn assert_suggestible(&self, run_id: i64, suggestion: &Suggestion) -> Result<()> {
        let record_id = read_run(&self.pool, run_id).await?.record_id;
        let record = read_record(&self.pool, record_id).await?.record;
        let config = lifecycle_config(&self.pool, record_id).await?;
        let events = read_events(&self.pool, record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        assert_stage(suggestion, &state)?;
        if suggestion.choice == SuggestedChoice::DropCriteria {
            let criteria = suggestion.criteria.as_deref().unwrap_or_default();
            dropped_of(DROP_CRITERIA, criteria, &record)?;
        }
        Ok(())
    }

    /// The agent gives its run back and asks the owner; the Ticket shows the question as a card.
    pub async fn ask_owner(&self, run_id: i64, token: &str, question: AgentQuestion) -> Result<()> {
        if let Some(suggestion) = &question.suggestion {
            self.assert_suggestible(run_id, suggestion).await?;
        }
        let asked = AppEvent::QuestionAsked {
            reason: "agent".to_owned(),
            options: question.options,
            text: Some(question.text),
            suggestion: question.suggestion,
        };
        self.raise(run_id, token, asked).await
    }

    /// The agent gives its run back because it lacks `need`; the owner resumes or discards.
    pub async fn park_on_need(&self, run_id: i64, token: &str, need: &str) -> Result<()> {
        let asked = AppEvent::QuestionAsked {
            reason: "parked".to_owned(),
            options: PARKED_OPTIONS.map(str::to_owned).to_vec(),
            text: Some(need.to_owned()),
            suggestion: None,
        };
        self.raise(run_id, token, asked).await
    }
}
