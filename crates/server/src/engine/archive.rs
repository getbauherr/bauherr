use bauherr_core::decisions::{DecisionError, Person, may_decide, not_planned};
use bauherr_core::events::{Actor, AppEvent, Closed};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{can_archive, fold_options};
use bauherr_core::stages::Effect;
use bauherr_core::state::State;
use sqlx::PgConnection;

use super::effects::{PR, mirror_item};
use super::{Core, EngineError, Result, append, lifecycle_config};
use crate::store::events::read_events;
use crate::store::records::{StoredRecord, read_record};

const NOT_RESTORABLE: &str =
    "Only an archived or forge-closed ticket can be restored: reload the page.";
const PULL_CLOSED: &str =
    "The pull request was closed on the forge: reopen it there and the ticket follows.";

fn restorable(state: &State) -> bool {
    matches!(state.closed, Some(Closed::Archived | Closed::ClosedOnForge))
}

fn invalid<T>(message: String) -> Result<T> {
    Err(DecisionError::InvalidDecision(message).into())
}

impl Core {
    async fn state_of(&self, db: &mut PgConnection, record_id: i64) -> Result<State> {
        let config = lifecycle_config(&mut *db, record_id).await?;
        let events = read_events(db, record_id).await?;
        Ok(fold(events.iter().map(|e| &e.event), fold_options(&config)))
    }

    async fn deciding(&self, record_id: i64, person: &Person) -> Result<(StoredRecord, State)> {
        let mut conn = self.conn().await?;
        let stored = read_record(&mut *conn, record_id).await?;
        if !may_decide(person, stored.workspace) {
            return Err(DecisionError::NotAllowedToDecide(format!(
                "Person {} may not decide on record {record_id}: ask a Bauherr of it.",
                person.id
            ))
            .into());
        }
        let state = self.state_of(&mut conn, record_id).await?;
        Ok((stored, state))
    }

    async fn closed_by_adopted_pull(&self, stored: &StoredRecord) -> Result<bool> {
        let Some(adopted) = &stored.record.source.adopted else {
            return Ok(false);
        };
        let Some(item) = mirror_item(&self.pool, stored, PR, adopted.pr).await? else {
            return Ok(false);
        };
        let state: Option<String> =
            sqlx::query_scalar("SELECT state FROM mirror_items WHERE id = $1")
                .bind(item)
                .fetch_optional(&self.pool)
                .await?;
        Ok(state.as_deref() == Some("closed"))
    }

    async fn append_if(
        &self,
        record_id: i64,
        person: &Person,
        event: AppEvent,
        allowed: fn(&State) -> bool,
    ) -> Result<()> {
        self.locked(record_id, async |conn: &mut PgConnection| {
            if allowed(&self.state_of(&mut *conn, record_id).await?) {
                append(conn, record_id, event, Actor::Owner, Some(&person.id)).await?;
            }
            Ok::<_, EngineError>(())
        })
        .await
    }

    async fn drop_with(
        &self,
        reason: Closed,
        record_id: i64,
        person: &Person,
        note: Option<&str>,
    ) -> Result<()> {
        let (verb, done) = match reason {
            Closed::Archived => ("Archived", "archived"),
            _ => ("Discarded", "discarded"),
        };
        let (_, state) = self.deciding(record_id, person).await?;
        if !can_archive(&state) {
            return invalid(format!(
                "Only a ticket before Ship that is still open can be {done}: reload the page."
            ));
        }
        let closed = AppEvent::TicketClosed {
            reason,
            note: note.map(str::to_owned),
        };
        self.append_if(record_id, person, closed, can_archive)
            .await?;
        self.advance(record_id).await?;
        self.run_effects(record_id, &not_planned(verb, person, note))
            .await
    }

    pub(super) async fn archive(
        &self,
        record_id: i64,
        person: &Person,
        note: Option<&str>,
    ) -> Result<()> {
        self.drop_with(Closed::Archived, record_id, person, note)
            .await
    }

    pub(super) async fn discard(
        &self,
        record_id: i64,
        person: &Person,
        note: Option<&str>,
    ) -> Result<()> {
        self.drop_with(Closed::Discarded, record_id, person, note)
            .await
    }

    pub(super) async fn restore(&self, record_id: i64, person: &Person) -> Result<()> {
        let (stored, state) = self.deciding(record_id, person).await?;
        if !restorable(&state) {
            return invalid(NOT_RESTORABLE.to_owned());
        }
        let on_forge = state.closed == Some(Closed::ClosedOnForge);
        if on_forge && self.closed_by_adopted_pull(&stored).await? {
            return invalid(PULL_CLOSED.to_owned());
        }
        self.run_effects(record_id, &[Effect::Reopen]).await?;
        let restored = AppEvent::TicketRestored {};
        self.append_if(record_id, person, restored, restorable)
            .await?;
        self.advance(record_id).await
    }
}
