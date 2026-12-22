//! Intake: which forge issues become Tickets, what to ask the reporter and when to remind.

mod adopt;
mod eval;
mod facts;
mod lines;
mod timing;

use std::collections::HashMap;
use std::hash::BuildHasher;

use chrono::{DateTime, Utc};

use crate::events::AppEvent;
use crate::limits::read::words;
use crate::record::schema::{RecordSource, SourceForge};

pub use adopt::{
    AdoptRow, AdoptablePull, Adoption, AdoptionCandidate, LinkedIssue, adopted_source, adoption,
    adoptions, pull_adopted,
};
pub use eval::{
    Asked, Check, EvalCase, Evaluation, REQUIRED_VARIABLES, Settled, THRESHOLD, assert_configured,
    cases, evaluate, settle_after_fix, settle_first,
};
pub use facts::{
    FactsComment, FactsInput, FactsRound, FactsSimilar, IntakeFacts, QUESTIONS_HEADING_PREFIX,
    SIMILAR_LIMIT, intake_facts, missing_fields, questions_body, questions_heading,
    questions_round, required_fields, rounds_of, sections_of,
};
pub use timing::{Due, REMINDER, ReporterTiming, question_posted_at, reporter_due};

pub const INTAKE_LABEL: &str = "bauherr:intake";
pub const DAY_MS: i64 = 86_400_000;
pub const DEFAULT_OUTSIDE_ISSUES_PER_DAY: i64 = 5;
pub const DEFAULT_BACKLOG_BRIEF_LIMIT: i64 = 5;

/// An event as the log stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub id: i64,
    pub created_at: DateTime<Utc>,
    pub event: AppEvent,
}

words! {
    pub enum ItemKind {
        Issue = "issue",
        Pr = "pr",
    }
}

words! {
    pub enum ItemState {
        Open = "open",
        Closed = "closed",
        Merged = "merged",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntakeItem {
    pub kind: ItemKind,
    pub state: ItemState,
    pub gone: bool,
    pub author: String,
    pub author_trusted: bool,
    pub author_is_bot: bool,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntakeSettings {
    pub excluded_labels: Vec<String>,
    pub outside_issues_per_day: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Enter,
    Hold,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub action: Action,
    pub reason: &'static str,
}

const fn choose(action: Action, reason: &'static str) -> Selection {
    Selection { action, reason }
}

fn skip_reason(item: &IntakeItem, settings: &IntakeSettings) -> Option<&'static str> {
    if item.kind != ItemKind::Issue {
        Some("not-an-issue")
    } else if item.state != ItemState::Open {
        Some("closed")
    } else if item.gone {
        Some("gone")
    } else if item.author_is_bot {
        Some("bot")
    } else if !item.assignees.is_empty() {
        Some("assigned")
    } else if item
        .labels
        .iter()
        .any(|label| settings.excluded_labels.contains(label))
    {
        Some("excluded-label")
    } else {
        None
    }
}

/// What to do with a forge item: `admitted_today` counts, per author, the outside issues entered in the last 24 h.
pub fn select<S: BuildHasher>(
    item: &IntakeItem,
    settings: &IntakeSettings,
    admitted_today: &HashMap<String, i64, S>,
) -> Selection {
    if let Some(reason) = skip_reason(item, settings) {
        return choose(Action::Skip, reason);
    }
    if item.author_trusted {
        return choose(Action::Enter, "trusted-author");
    }
    if !item.labels.iter().any(|label| label == INTAKE_LABEL) {
        return choose(Action::Hold, "outside-author");
    }
    let admitted = admitted_today.get(&item.author).copied().unwrap_or(0);
    if admitted >= settings.outside_issues_per_day {
        choose(Action::Hold, "budget")
    } else {
        choose(Action::Enter, "intake-label")
    }
}

/// An open issue without a Ticket yet, with what `select` and the new Ticket's source need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub product: i64,
    pub forge: SourceForge,
    pub repo: String,
    pub number: i64,
    pub created_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
    pub imported: bool,
    pub readiness: Option<String>,
    pub item: IntakeItem,
    pub settings: IntakeSettings,
}

impl Candidate {
    /// A ticket the factory asked for itself: it skips the Intake model.
    pub fn asked_by_factory(&self) -> bool {
        self.readiness.is_some()
    }

    /// The source of the Ticket this issue becomes.
    pub fn source(&self) -> RecordSource {
        RecordSource {
            forge: self.forge,
            repo: self.repo.clone(),
            number: self.number,
            reporter: self.item.author.clone(),
            reporter_role: None,
            external: !self.item.author_trusted,
            backlog: is_backlog(self.created_at, self.connected_at),
            adopted: None,
            readiness: self.readiness.clone(),
            alert: None,
        }
    }
}

/// An issue created before its product connected a repository belongs to the backlog.
pub fn is_backlog(created_at: DateTime<Utc>, connected_at: Option<DateTime<Utc>>) -> bool {
    connected_at.is_some_and(|connected| created_at < connected)
}

/// Per product, per author: the outside issues entered in the last 24 h.
pub type Admitted = HashMap<i64, HashMap<String, i64>>;

/// The issues in order with their selection. Facts asked by the factory count as trusted; an outside issue that
/// enters takes one slot of the author's budget for the rest of the batch.
pub fn classify(candidates: Vec<Candidate>, mut admitted: Admitted) -> Vec<(Candidate, Selection)> {
    candidates
        .into_iter()
        .map(|mut candidate| {
            if candidate.asked_by_factory() {
                candidate.item.author_trusted = true;
                candidate.item.author_is_bot = false;
            }
            let counts = admitted.entry(candidate.product).or_default();
            let selection = select(&candidate.item, &candidate.settings, counts);
            if selection.action == Action::Enter && !candidate.item.author_trusted {
                *counts.entry(candidate.item.author.clone()).or_insert(0) += 1;
            }
            (candidate, selection)
        })
        .collect()
}

/// Whether a backlog Brief may start: `others` is the number of other open backlog Briefs of the product.
pub fn pacing_refusal(others: i64, limit: Option<i64>) -> Option<String> {
    let limit = limit.unwrap_or(DEFAULT_BACKLOG_BRIEF_LIMIT);
    (others >= limit).then(|| {
        format!("{others} Brief cards of backlog tickets wait on the owner (limit {limit})")
    })
}
