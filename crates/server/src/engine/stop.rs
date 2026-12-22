use bauherr_core::decisions::{DecisionError, Person, may_decide};
use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{can_go_back, fold_options};
use sqlx::PgConnection;

use super::{Engine, EngineError, Result, append, lifecycle_config};
use crate::db;
use crate::runs::leases::release_live;
use crate::store::events::read_events;
use crate::store::records::read_record;

pub const STOP_TEXT: &str = "You stopped the run.";

impl Engine {
    async fn release_runs(
        &self,
        conn: &mut PgConnection,
        record_id: i64,
        person: &Person,
        verb: &str,
    ) -> Result<()> {
        let stored = read_record(&mut *conn, record_id).await?;
        if !may_decide(person, stored.workspace) {
            return Err(DecisionError::NotAllowedToDecide(format!(
                "Person {} may not {verb} a run of record {record_id}: ask a Bauherr of it.",
                person.id
            ))
            .into());
        }
        let runs = release_live(&mut *conn, record_id, self.now(), None).await?;
        if runs.is_empty() {
            return Err(EngineError::NothingToStop(format!(
                "Record {record_id} has no run to {verb}: reload the page."
            )));
        }
        for run in runs {
            let released = AppEvent::RunReleased {
                stage: run.stage,
                run_id: run.id.to_string(),
            };
            append(
                &mut *conn,
                record_id,
                released,
                Actor::Owner,
                Some(&person.id),
            )
            .await?;
        }
        Ok(())
    }

    /// The owner ends the live run; the Ticket asks how to go on.
    pub async fn stop_run(&self, record_id: i64, person: &Person) -> Result<()> {
        db::with_record_lock(&self.pool, record_id, async |conn: &mut PgConnection| {
            let config = lifecycle_config(&mut *conn, record_id).await?;
            self.release_runs(&mut *conn, record_id, person, "stop")
                .await?;
            let events = read_events(&mut *conn, record_id).await?;
            let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
            let options: &[&str] = if can_go_back(&state) {
                &["retry", "back-to-brief", "discard"]
            } else {
                &["retry", "discard"]
            };
            let asked = AppEvent::QuestionAsked {
                reason: "stopped".to_owned(),
                options: options.iter().map(|&option| option.to_owned()).collect(),
                text: Some(STOP_TEXT.to_owned()),
                suggestion: None,
            };
            append(conn, record_id, asked, Actor::Owner, Some(&person.id)).await
        })
        .await?;
        self.advance(record_id).await
    }

    /// The owner ends the live run and the Ticket queues a fresh one.
    pub async fn restart_run(&self, record_id: i64, person: &Person) -> Result<()> {
        db::with_record_lock(&self.pool, record_id, async |conn: &mut PgConnection| {
            self.release_runs(conn, record_id, person, "restart").await
        })
        .await?;
        self.advance(record_id).await
    }
}
