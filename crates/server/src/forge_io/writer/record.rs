use bauherr_core::events::{Stage, WriteKind};
use bauherr_core::text::disclosure::{disclosed, hash_body, plan_stage_labels};
use bauherr_forge::{CloseReason, Comment, NewPullRequest, PullRequest};

use super::branch::{BranchUpdate, bring_up_to_date};
use super::merge::settle_merge;
use super::session::{ISSUE, PR, Session};
use super::store::{
    forge_kind, save_closed, save_head, save_labels, save_reopened, save_status_comment,
};
use super::{ForgeWriter, Place, Result, Target, WriteError};

impl ForgeWriter {
    async fn mirror_comment(
        &self,
        session: &Session,
        target: Target,
        comment: &Comment,
    ) -> Result<()> {
        self.mirror
            .upsert_comment(session.row.workspace, target.item_id, comment)
            .await?;
        Ok(())
    }

    /// Gives the issue the label of `stage` and takes every other stage label away. Labels outside
    /// `bauherr:stage:` stay.
    pub async fn set_stage_label(&self, target: Target, stage: Stage) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let call = async {
            let current = forge.get_issue(&row.repo, row.number).await?.labels;
            let plan = plan_stage_labels(&current, stage);
            if !plan.add.is_empty() {
                forge.add_labels(&row.repo, row.number, &plan.add).await?;
            }
            if !plan.remove.is_empty() {
                forge
                    .remove_labels(&row.repo, row.number, &plan.remove)
                    .await?;
            }
            Ok(plan.next)
        };
        let labels = self
            .perform(target, WriteKind::StageLabel, &session, call)
            .await?;
        save_labels(&self.pool, target.item_id, &labels).await?;
        Ok(())
    }

    /// Posts the status comment of the record, or edits the one it has. An unchanged body writes nothing.
    pub async fn upsert_status_comment(&self, target: Target, body: &str) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let text = disclosed(body);
        let hash = hash_body(&text);
        if row.status_comment_id.is_some() && row.status_comment_hash.as_deref() == Some(&hash) {
            return Ok(());
        }
        let call = async {
            Ok(match &row.status_comment_id {
                None => forge.comment_on_issue(&row.repo, row.number, &text).await?,
                Some(id) => {
                    forge
                        .update_issue_comment(&row.repo, row.number, id, &text)
                        .await?
                }
            })
        };
        let comment = self
            .perform(target, WriteKind::StatusComment, &session, call)
            .await?;
        save_status_comment(&self.pool, target.record_id, &comment.id, &hash).await?;
        self.mirror_comment(&session, target, &comment).await
    }

    /// Comments on the issue once per `key`: a comment that carries the key's marker is not posted again.
    pub async fn comment_on_ticket(&self, target: Target, key: &str, body: &str) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let marker = format!("<!-- bauherr:comment:{key} -->");
        let listed = forge
            .list_issue_comments(&row.repo, row.number, None)
            .await
            .map_err(WriteError::from);
        let earlier = self.noted(row.connection, listed).await?;
        if earlier.iter().any(|comment| comment.body.contains(&marker)) {
            return Ok(());
        }
        let text = format!("{}\n\n{marker}", disclosed(body));
        let call = async { Ok(forge.comment_on_issue(&row.repo, row.number, &text).await?) };
        let comment = self
            .perform(target, WriteKind::Comment, &session, call)
            .await?;
        self.mirror_comment(&session, target, &comment).await
    }

    pub async fn post_question(&self, target: Target, body: &str) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let text = disclosed(body);
        let call = async { Ok(forge.comment_on_issue(&row.repo, row.number, &text).await?) };
        let comment = self
            .perform(target, WriteKind::Question, &session, call)
            .await?;
        self.mirror_comment(&session, target, &comment).await
    }

    /// Squash-merges the pull request when its head is still `expected_head_sha`, marking a draft ready
    /// first. Returns the merge commit.
    pub async fn merge_pull_request(
        &self,
        target: Target,
        expected_head_sha: &str,
    ) -> Result<String> {
        let session = self.open(target, PR).await?;
        let Session { row, forge } = &session;
        let call = async {
            let pull = forge.get_pull_request(&row.repo, row.number).await?;
            if pull.head_sha != expected_head_sha {
                return Err(WriteError::HeadMoved(format!(
                    "{}#{} head is {}, not {expected_head_sha}.",
                    row.repo, row.number, pull.head_sha
                )));
            }
            if pull.draft {
                forge.mark_pull_request_ready(&row.repo, row.number).await?;
            }
            let merged = forge
                .merge_pull_request(&row.repo, row.number, expected_head_sha)
                .await;
            match merged {
                Ok(sha) => Ok(sha),
                Err(error) => {
                    let kind = forge_kind(&row.connection_kind);
                    settle_merge(forge.as_ref(), kind, &row.repo, row.number, error).await
                }
            }
        };
        let sha = self
            .perform(target, WriteKind::Merge, &session, call)
            .await?;
        save_closed(&self.pool, target.item_id, "merged", self.clock.now()).await?;
        Ok(sha)
    }

    /// Merges the base branch into the pull request's branch; `retarget` moves the pull request onto the
    /// default branch first.
    pub async fn update_pull_request_branch(
        &self,
        target: Target,
        retarget: bool,
    ) -> Result<BranchUpdate> {
        let session = self.open(target, PR).await?;
        let Session { row, forge } = &session;
        let call = bring_up_to_date(forge.as_ref(), &row.repo, row.number, retarget);
        let update = self
            .perform(target, WriteKind::UpdateBranch, &session, call)
            .await?;
        if let BranchUpdate::Updated { head_sha } = &update {
            save_head(&self.pool, target.item_id, head_sha).await?;
        }
        Ok(update)
    }

    /// Opens a pull request for the ticket; `target` names the ticket's issue.
    pub async fn open_pull_request(
        &self,
        target: Target,
        input: NewPullRequest,
    ) -> Result<PullRequest> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let new = NewPullRequest {
            body: disclosed(&input.body),
            ..input
        };
        let call = async { Ok(forge.open_pull_request(&row.repo, new).await?) };
        let pull = self
            .perform(target, WriteKind::PullRequest, &session, call)
            .await?;
        let place = Place {
            workspace: row.workspace,
            product: row.product,
            source: row.source,
            repo: row.repo.clone(),
        };
        self.mirror
            .upsert_pull(&place, &pull, self.clock.now())
            .await?;
        Ok(pull)
    }

    /// One review comment on the pull request, without an approval.
    pub async fn review_pull_request(&self, target: Target, body: &str) -> Result<()> {
        let session = self.open(target, PR).await?;
        let Session { row, forge } = &session;
        let text = disclosed(body);
        let call = async {
            Ok(forge
                .review_pull_request(&row.repo, row.number, &text)
                .await?)
        };
        let comment = self
            .perform(target, WriteKind::Review, &session, call)
            .await?;
        self.mirror_comment(&session, target, &comment).await
    }

    pub async fn close_issue(&self, target: Target, reason: CloseReason) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let call = async { Ok(forge.close_issue(&row.repo, row.number, reason).await?) };
        self.perform(target, WriteKind::Close, &session, call)
            .await?;
        save_closed(&self.pool, target.item_id, "closed", self.clock.now()).await?;
        Ok(())
    }

    pub async fn reopen_issue(&self, target: Target) -> Result<()> {
        let session = self.open(target, ISSUE).await?;
        let Session { row, forge } = &session;
        let call = async { Ok(forge.reopen_issue(&row.repo, row.number).await?) };
        self.perform(target, WriteKind::Reopen, &session, call)
            .await?;
        save_reopened(&self.pool, target.item_id).await?;
        Ok(())
    }
}
