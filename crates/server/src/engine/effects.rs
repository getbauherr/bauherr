use bauherr_core::events::{Actor, AppEvent, CloseReason, Deferred, Target as Place, WriteKind};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::fold_options;
use bauherr_core::stages::Effect;
use bauherr_core::state::State;
use bauherr_core::text::status::{StatusInput, render_status};
use sqlx::PgExecutor;

use super::{Engine, Result, append, lifecycle_config};
use crate::api::iso;
use crate::forge_io::limits::{hold_for_record_error, hold_of_record};
use crate::forge_io::writer::{ForgeWriter, Target, WriteError};
use crate::store::events::{StoredEvent, read_events};
use crate::store::records::{StoredRecord, read_record};

pub(super) const ISSUE: &str = "issue";
pub(super) const PR: &str = "pr";

/// The mirrored issue (`issue`) or pull request (`pr`) `number` of the record's repository.
pub async fn mirror_item(
    db: impl PgExecutor<'_>,
    stored: &StoredRecord,
    kind: &str,
    number: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT id FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = $4",
    )
    .bind(stored.workspace)
    .bind(&stored.record.source.repo)
    .bind(number)
    .bind(kind)
    .fetch_optional(db)
    .await
}

const fn forge_reason(reason: CloseReason) -> bauherr_forge::CloseReason {
    match reason {
        CloseReason::Completed => bauherr_forge::CloseReason::Completed,
        CloseReason::NotPlanned => bauherr_forge::CloseReason::NotPlanned,
        CloseReason::Duplicate => bauherr_forge::CloseReason::Duplicate,
    }
}

const fn kind_of(effect: &Effect) -> WriteKind {
    match effect {
        Effect::Question { .. } => WriteKind::Question,
        Effect::Close { .. } => WriteKind::Close,
        Effect::Reopen => WriteKind::Reopen,
        Effect::Status => WriteKind::StatusComment,
        Effect::Review { .. } => WriteKind::Review,
    }
}

fn place_of(stored: &StoredRecord, effect: &Effect) -> Place {
    let source = &stored.record.source;
    let number = match effect {
        Effect::Review { pr, .. } => *pr,
        _ => source.number,
    };
    Place {
        repo: source.repo.clone(),
        number,
    }
}

fn deferral(effect: &Effect, target: Place, held: Option<bool>) -> Deferred {
    match effect.clone() {
        Effect::Question { body } => Deferred::Question { target, body, held },
        Effect::Close { reason } => Deferred::Close {
            target,
            reason,
            held,
        },
        Effect::Review { body, .. } => Deferred::Review { target, body, held },
        Effect::Status => Deferred::StatusComment { target, held },
        Effect::Reopen => Deferred::Reopen { target, held },
    }
}

pub(super) const fn deferred_kind(write: &Deferred) -> WriteKind {
    match write {
        Deferred::Question { .. } => WriteKind::Question,
        Deferred::Close { .. } => WriteKind::Close,
        Deferred::Review { .. } => WriteKind::Review,
        Deferred::StatusComment { .. } => WriteKind::StatusComment,
        Deferred::Reopen { .. } => WriteKind::Reopen,
    }
}

const fn changes_state(kind: WriteKind) -> bool {
    matches!(kind, WriteKind::Close | WriteKind::Reopen)
}

/// Whether the newest deferral of the kind's group is this kind and no write of the kind was done since.
fn already_deferred(events: &[StoredEvent], kind: WriteKind) -> bool {
    let same_group =
        |other: WriteKind| other == kind || (changes_state(kind) && changes_state(other));
    let last = events.iter().rev().find_map(|stored| match &stored.event {
        AppEvent::ForgeWriteDeferred { write } if same_group(deferred_kind(write)) => {
            Some((stored.id, deferred_kind(write)))
        }
        _ => None,
    });
    let Some((id, last_kind)) = last else {
        return false;
    };
    last_kind == kind && !events.iter().any(|stored| {
        stored.id > id
            && matches!(&stored.event, AppEvent::ForgeWriteDone { kind: done, .. } if *done == kind)
    })
}

fn waiting_on_conflict(state: &State) -> Option<&str> {
    let conflict = state.conflict.as_ref()?;
    let patch = state.patch.as_ref()?;
    (state.adopted && conflict.patch_id == patch.id).then_some(conflict.base.as_str())
}

fn is_quiet(event: &AppEvent) -> bool {
    matches!(
        event,
        AppEvent::ForgeWriteStarted { .. }
            | AppEvent::ForgeWriteDone { .. }
            | AppEvent::ForgeWriteFailed { .. }
            | AppEvent::ForgeWriteDeferred { .. }
            | AppEvent::RequestCommented { .. }
            | AppEvent::RunCommentsDelivered { .. }
    )
}

impl Engine {
    async fn log(&self, record_id: i64, event: AppEvent) -> Result<()> {
        append(&self.pool, record_id, event, Actor::Factory, None).await
    }

    async fn write_status(
        &self,
        stored: &StoredRecord,
        target: Target,
        writer: &ForgeWriter,
    ) -> Result<(), WriteError> {
        let events = read_events(&self.pool, stored.id).await?;
        let config = lifecycle_config(&self.pool, stored.id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        let changed = events.iter().rev().find(|e| !is_quiet(&e.event));
        let changed_at = changed.map(|stored| iso(stored.created_at));
        let body = render_status(&StatusInput {
            record: &stored.record,
            stage: state.stage,
            pr: state.patch.as_ref().map(|patch| patch.pr),
            changed_at: changed_at.as_deref(),
            conflict: waiting_on_conflict(&state),
        });
        writer.set_stage_label(target, state.stage).await?;
        writer.upsert_status_comment(target, &body).await
    }

    async fn perform(
        &self,
        stored: &StoredRecord,
        target: Target,
        effect: &Effect,
        writer: &ForgeWriter,
    ) -> Result<(), WriteError> {
        match effect {
            Effect::Question { body } => writer.post_question(target, body).await,
            Effect::Close { reason } => writer.close_issue(target, forge_reason(*reason)).await,
            Effect::Reopen => writer.reopen_issue(target).await,
            Effect::Status => self.write_status(stored, target, writer).await,
            Effect::Review { body, .. } => writer.review_pull_request(target, body).await,
        }
    }

    async fn defer_until_held_ends(&self, stored: &StoredRecord, effect: &Effect) -> Result<()> {
        let events = read_events(&self.pool, stored.id).await?;
        if already_deferred(&events, kind_of(effect)) {
            return Ok(());
        }
        let write = deferral(effect, place_of(stored, effect), Some(true));
        self.log(stored.id, AppEvent::ForgeWriteDeferred { write })
            .await
    }

    /// A refused write of an observing Product is kept as a draft, except the status comment and a reopen;
    /// every other refusal is noted as failed.
    async fn record_refusal(
        &self,
        stored: &StoredRecord,
        effect: &Effect,
        error: &WriteError,
    ) -> Result<()> {
        let target = place_of(stored, effect);
        let draft = !matches!(effect, Effect::Status | Effect::Reopen);
        let event = if draft && matches!(error, WriteError::ProductObserving(_)) {
            AppEvent::ForgeWriteDeferred {
                write: deferral(effect, target, None),
            }
        } else {
            AppEvent::ForgeWriteFailed {
                kind: kind_of(effect),
                target,
                reason: error.to_string(),
            }
        };
        self.log(stored.id, event).await
    }

    async fn settle_failure(
        &self,
        stored: &StoredRecord,
        effect: &Effect,
        error: &WriteError,
    ) -> Result<()> {
        let held = match error {
            WriteError::Held(_) => true,
            WriteError::Forge(forge) => {
                let mut conn = self.conn().await?;
                hold_for_record_error(&mut conn, stored.id, forge, self.now())
                    .await?
                    .is_some()
            }
            _ => false,
        };
        if held {
            self.defer_until_held_ends(stored, effect).await?;
        }
        let refused = matches!(
            error,
            WriteError::ProductObserving(_)
                | WriteError::TargetNotFound(_)
                | WriteError::WrongItemKind(_)
        );
        if refused {
            self.record_refusal(stored, effect, error).await?;
        }
        Ok(())
    }

    /// Writes the effects to the forge, one after the other. A write that cannot go out now is kept as a
    /// deferred event for `send_deferred` or `send_held`; a forge failure never fails the caller. Without a
    /// forge writer, and for a Ticket whose issue is not mirrored, nothing happens.
    pub async fn run_effects(&self, record_id: i64, effects: &[Effect]) -> Result<()> {
        let Some(writer) = &self.forge else {
            return Ok(());
        };
        if effects.is_empty() {
            return Ok(());
        }
        let stored = read_record(&self.pool, record_id).await?;
        for effect in effects {
            let (kind, number) = match effect {
                Effect::Review { pr, .. } => (PR, *pr),
                _ => (ISSUE, stored.record.source.number),
            };
            let Some(item_id) = mirror_item(&self.pool, &stored, kind, number).await? else {
                continue;
            };
            let held = {
                let mut conn = self.conn().await?;
                hold_of_record(&mut conn, record_id, self.now()).await?
            };
            if held.is_some() {
                self.defer_until_held_ends(&stored, effect).await?;
                continue;
            }
            let target = Target { record_id, item_id };
            if let Err(error) = self.perform(&stored, target, effect, writer).await {
                tracing::warn!(record_id, %error, "a forge effect did not go out");
                self.settle_failure(&stored, effect, &error).await?;
            }
        }
        Ok(())
    }
}
