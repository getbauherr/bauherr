use bauherr_core::events::{AppEvent, Stage};
use bauherr_core::limits::js_trim;
use bauherr_core::stages::Effect;
use bauherr_forge::ForgeError;

use super::Result;
use super::advance::{Ctx, Outcome};
use super::effects::{PR, mirror_item};
use crate::forge_io::limits::{hold_for_record_error, hold_of_record};
use crate::forge_io::writer::{BranchUpdate, Target, is_fixable_refusal, stack_base_of};
use crate::state::{MergeError, MergeTarget};
use crate::store::records::WaitingOn;

enum Attempt {
    Event(Box<AppEvent>),
    Pending(String),
    Again,
}

impl Ctx<'_> {
    /// Brings the pull request's branch up to date with its base. `true` when that changed the Ticket, so
    /// the step starts over. `moved` also takes a head that differs from the patch's as a change.
    pub(super) async fn bring_up(&self, retarget: bool, moved: bool) -> Result<bool> {
        let engine = self.engine;
        let (Some(writer), Some(patch), false) =
            (&engine.forge, &self.state.patch, self.state.adopted)
        else {
            return Ok(false);
        };
        let Some(item_id) = mirror_item(&engine.pool, &self.stored, PR, patch.pr).await? else {
            return Ok(false);
        };
        let target = Target {
            record_id: self.id(),
            item_id,
        };
        let patch_id = patch.id.clone();
        match writer.update_pull_request_branch(target, retarget).await {
            Ok(BranchUpdate::Updated { head_sha }) => {
                self.append(AppEvent::PullUpdated { patch_id, head_sha })
                    .await?;
            }
            Ok(BranchUpdate::Current { head_sha }) if moved && head_sha != patch.head_sha => {
                self.append(AppEvent::PullUpdated { patch_id, head_sha })
                    .await?;
            }
            Ok(BranchUpdate::Conflict { base }) => {
                self.append(AppEvent::PullConflicted { patch_id, base })
                    .await?;
                engine.run_effects(self.id(), &[Effect::Status]).await?;
            }
            Ok(BranchUpdate::Current { .. }) | Err(_) => return Ok(false),
        }
        Ok(true)
    }

    async fn merge_failure(&self, error: MergeError) -> Result<Attempt> {
        if let MergeError::Forge(ForgeError::MergePending { message }) = error {
            return Ok(Attempt::Pending(message));
        }
        if is_fixable_refusal(&error) && self.bring_up(false, true).await? {
            return Ok(Attempt::Again);
        }
        if let MergeError::Forge(forge) = &error {
            let engine = self.engine;
            let mut conn = engine.conn().await?;
            let held = hold_for_record_error(&mut conn, self.id(), forge, engine.now()).await?;
            if let Some(hold) = held {
                return Ok(Attempt::Pending(hold.message));
            }
        }
        let message = error.to_string();
        let reason = if js_trim(&message).is_empty() {
            "merge failed".to_owned()
        } else {
            message
        };
        Ok(Attempt::Event(Box::new(AppEvent::RunFailed {
            stage: Stage::Ship,
            run_id: "merge".to_owned(),
            reason,
        })))
    }

    async fn attempt_merge(&self) -> Result<Attempt> {
        let engine = self.engine;
        let (Some(patch), Some(verdict)) = (&self.state.patch, &self.state.verdict) else {
            let unverified = MergeError::NotReady("no verified patch to merge".to_owned());
            return self.merge_failure(unverified).await;
        };
        let waiting = {
            let mut conn = engine.conn().await?;
            hold_of_record(&mut conn, self.id(), engine.now()).await?
        };
        if let Some(hold) = waiting {
            return Ok(Attempt::Pending(hold.message));
        }
        let target = MergeTarget {
            record_id: self.id(),
            repo: self.stored.record.source.repo.clone(),
            pr: patch.pr,
            head_sha: verdict.head_sha.clone(),
        };
        match engine.merge.merge(&target).await {
            Ok(sha) => Ok(Attempt::Event(Box::new(AppEvent::ShipMerged { sha }))),
            Err(error) => self.merge_failure(error).await,
        }
    }

    pub(super) async fn merge_step(&self) -> Result<Outcome> {
        let engine = self.engine;
        let base = match &self.state.patch {
            Some(patch) => {
                let mut conn = engine.conn().await?;
                stack_base_of(&mut conn, &self.stored, patch.pr).await?
            }
            None => None,
        };
        if let Some(base) = base {
            if base.open {
                let reason = format!("Waiting for #{} to merge first", base.number);
                self.park(Some(&reason)).await?;
                self.project(WaitingOn::Nobody, None, self.state.stage)
                    .await?;
                return Ok(Outcome::Stop);
            }
            if self.bring_up(true, false).await? {
                return Ok(Outcome::Repeat);
            }
        }
        match self.attempt_merge().await? {
            Attempt::Pending(message) => {
                self.park(Some(&format!("Merge will be retried: {message}")))
                    .await?;
                self.project(WaitingOn::Agents, None, self.state.stage)
                    .await?;
                Ok(Outcome::Stop)
            }
            Attempt::Event(event) => {
                self.unpark().await?;
                self.append(*event).await?;
                Ok(Outcome::Repeat)
            }
            Attempt::Again => {
                self.unpark().await?;
                Ok(Outcome::Repeat)
            }
        }
    }
}
