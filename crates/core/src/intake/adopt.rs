use std::collections::HashSet;

use chrono::{DateTime, Utc};

use super::{ItemState, is_backlog};
use crate::events::AppEvent;
use crate::record::schema::{Adopted, RecordSource, SourceForge};

/// A pull request that closes issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptablePull {
    pub state: ItemState,
    pub draft: bool,
    pub gone: bool,
    pub author_is_bot: bool,
    pub author_trusted: bool,
    pub created_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedIssue {
    pub number: i64,
    pub state: ItemState,
    pub gone: bool,
    pub labels: Vec<String>,
    pub has_record: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adoption {
    Adopt { issue: i64 },
    Skip { reason: &'static str },
}

fn skip_reason(pull: &AdoptablePull) -> Option<&'static str> {
    if pull.state != ItemState::Open {
        Some("closed")
    } else if pull.draft {
        Some("draft")
    } else if pull.gone {
        Some("gone")
    } else if pull.head_sha.is_empty() {
        Some("no-head-commit")
    } else if pull.author_is_bot {
        Some("bot")
    } else if !pull.author_trusted {
        Some("outside-author")
    } else if pull
        .connected_at
        .is_none_or(|connected| pull.created_at >= connected)
    {
        Some("opened-after-connect")
    } else {
        None
    }
}

/// Whether an open pull request opened before the repository was connected is taken over as the Ticket of the one
/// open issue it closes.
pub fn adoption(
    pull: &AdoptablePull,
    linked: &[LinkedIssue],
    excluded_labels: &[String],
) -> Adoption {
    if let Some(reason) = skip_reason(pull) {
        return Adoption::Skip { reason };
    }
    let open: Vec<&LinkedIssue> = linked
        .iter()
        .filter(|issue| issue.state == ItemState::Open && !issue.gone)
        .collect();
    match open.as_slice() {
        [] => Adoption::Skip {
            reason: "no-open-issue",
        },
        [issue]
            if issue
                .labels
                .iter()
                .any(|label| excluded_labels.contains(label)) =>
        {
            Adoption::Skip {
                reason: "excluded-label",
            }
        }
        [issue] if issue.has_record => Adoption::Skip {
            reason: "has-record",
        },
        [issue] => Adoption::Adopt {
            issue: issue.number,
        },
        _ => Adoption::Skip {
            reason: "several-issues",
        },
    }
}

/// One open pull request as loaded, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptRow {
    pub workspace: i64,
    pub repo: String,
    pub pull: AdoptablePull,
    pub linked: Vec<LinkedIssue>,
    pub excluded_labels: Vec<String>,
}

/// The rows that adopt an issue, as `(row index, issue)`; of several pull requests for one issue the oldest wins.
pub fn adoptions(rows: &[AdoptRow]) -> Vec<(usize, i64)> {
    let mut taken = HashSet::new();
    rows.iter()
        .enumerate()
        .filter_map(
            |(index, row)| match adoption(&row.pull, &row.linked, &row.excluded_labels) {
                Adoption::Adopt { issue }
                    if taken.insert((row.workspace, row.repo.clone(), issue)) =>
                {
                    Some((index, issue))
                }
                _ => None,
            },
        )
        .collect()
}

/// An adopted pull request with its issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptionCandidate {
    pub forge: SourceForge,
    pub repo: String,
    pub pr: i64,
    pub head_sha: String,
    pub issue: i64,
    pub issue_author: String,
    pub issue_trusted: bool,
    pub issue_created_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
}

/// The source of the Ticket an adopted pull request becomes.
pub fn adopted_source(candidate: &AdoptionCandidate) -> RecordSource {
    RecordSource {
        forge: candidate.forge,
        repo: candidate.repo.clone(),
        number: candidate.issue,
        reporter: candidate.issue_author.clone(),
        reporter_role: None,
        external: !candidate.issue_trusted,
        backlog: is_backlog(candidate.issue_created_at, candidate.connected_at),
        adopted: Some(Adopted { pr: candidate.pr }),
        readiness: None,
        alert: None,
    }
}

/// The first event of an adopted Ticket.
pub fn pull_adopted(candidate: &AdoptionCandidate) -> AppEvent {
    AppEvent::PullAdopted {
        pr: candidate.pr,
        head_sha: candidate.head_sha.clone(),
        patch_id: format!("adopted:{}", candidate.head_sha),
    }
}
