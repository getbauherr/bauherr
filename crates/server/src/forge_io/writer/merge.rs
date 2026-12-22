use async_trait::async_trait;
use bauherr_forge::{Forge, ForgeError, ForgeKind, PullState};

use super::{ForgeWriter, Result, Target, WriteError};
use crate::state::{Merge, MergeError, MergeTarget};

const IN_PROGRESS: &str = "merge already in progress";
const HEAD_MOVED: &str = "head moved";
const FIXABLE: [&str; 11] = [
    "out of date",
    "not up to date",
    "not mergeable",
    "conflict",
    "cannot be merged",
    "cannot be created",
    "cannot be cleanly merged",
    "cannot be cleanly created",
    "head branch was modified",
    HEAD_MOVED,
    "sha does not match",
];

fn is_word(byte: Option<&u8>) -> bool {
    byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

fn names_behind(text: &str) -> bool {
    const WORD: &str = "behind";
    let bytes = text.as_bytes();
    text.match_indices(WORD).any(|(at, _)| {
        let before = at.checked_sub(1).and_then(|at| bytes.get(at));
        !is_word(before) && !is_word(bytes.get(at + WORD.len()))
    })
}

fn names_a_fixable_cause(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    FIXABLE.iter().any(|cause| text.contains(cause)) || names_behind(&text)
}

/// Whether the factory can mend what the forge refused the merge for: a branch that is behind or
/// conflicts, or a head that moved.
pub fn is_fixable_refusal(error: &MergeError) -> bool {
    let reason = match error {
        MergeError::Forge(ForgeError::MergeRefused { reason, .. }) => reason.as_str(),
        _ => "",
    };
    names_a_fixable_cause(&error.to_string()) || names_a_fixable_cause(reason)
}

fn is_transient(kind: ForgeKind, error: &ForgeError) -> bool {
    let in_progress = |message: &str| message.to_ascii_lowercase().contains(IN_PROGRESS);
    kind == ForgeKind::Github
        && match error {
            ForgeError::Transient {
                status: Some(status),
                ..
            } => *status >= 500,
            ForgeError::MergeRefused {
                status: Some(405),
                message,
                ..
            }
            | ForgeError::Rejected {
                status: 405,
                message,
            } => in_progress(message),
            _ => false,
        }
}

/// Reads the pull request again after GitHub answered a merge with a server error or "merge already in
/// progress": the merge may have gone through, or may still run.
pub(super) async fn settle_merge(
    forge: &dyn Forge,
    kind: ForgeKind,
    repo: &str,
    number: i64,
    error: ForgeError,
) -> Result<String> {
    if !is_transient(kind, &error) {
        return Err(error.into());
    }
    let pull = forge.get_pull_request(repo, number).await?;
    match (pull.state, pull.merge_sha) {
        (PullState::Merged, Some(sha)) if !sha.is_empty() => Ok(sha),
        (PullState::Open, _) => Err(WriteError::MergePending(error.to_string())),
        _ => Err(error.into()),
    }
}

fn merge_error(error: WriteError) -> MergeError {
    match error {
        WriteError::MergePending(message) => {
            MergeError::Forge(ForgeError::MergePending { message })
        }
        WriteError::Held(hold) => MergeError::Forge(ForgeError::MergePending {
            message: hold.message,
        }),
        WriteError::HeadMoved(message) => MergeError::Forge(ForgeError::MergeRefused {
            message,
            reason: HEAD_MOVED.to_owned(),
            status: None,
        }),
        WriteError::Forge(ForgeError::MergePending { message }) => MergeError::NotReady(message),
        WriteError::Forge(error) => MergeError::Forge(error),
        other => MergeError::NotReady(other.to_string()),
    }
}

#[async_trait]
impl Merge for ForgeWriter {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        let item: Option<i64> = sqlx::query_scalar(
            "SELECT i.id FROM mirror_items i JOIN records r ON r.id = $1
             WHERE i.workspace_id = r.workspace_id AND i.repo = $2 AND i.number = $3 AND i.kind = 'pr'",
        )
        .bind(target.record_id)
        .bind(&target.repo)
        .bind(target.pr)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| MergeError::NotReady(error.to_string()))?;
        let Some(item_id) = item else {
            return Err(MergeError::NotReady(format!(
                "Pull request {}#{} is not in the mirror yet: wait for the next sync.",
                target.repo, target.pr
            )));
        };
        let item = Target {
            record_id: target.record_id,
            item_id,
        };
        self.merge_pull_request(item, &target.head_sha)
            .await
            .map_err(merge_error)
    }
}
