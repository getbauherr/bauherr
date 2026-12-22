//! One plain sentence per event.

use crate::events::{AppEvent, AutoAccepted, Closed, Deferred, Stage, WriteKind};
use crate::limits::{is_js_space, utf16_len, utf16_prefix};

const EXCERPT: usize = 80;

const fn write_words(kind: WriteKind) -> &'static str {
    match kind {
        WriteKind::StageLabel => "the stage label",
        WriteKind::StatusComment => "the status comment",
        WriteKind::Question => "a question comment",
        WriteKind::Merge => "the merge",
        WriteKind::Close => "closing the issue",
        WriteKind::Reopen => "reopening the issue",
        WriteKind::PullRequest => "opening the pull request",
        WriteKind::Review => "a review comment",
        WriteKind::RelationAdd => "a ticket relation",
        WriteKind::RelationRemove => "removing a ticket relation",
        WriteKind::Comment => "a request comment",
        WriteKind::UpdateBranch => "bringing the branch up to date",
    }
}

const fn deferred_kind(write: &Deferred) -> WriteKind {
    match write {
        Deferred::Question { .. } => WriteKind::Question,
        Deferred::Close { .. } => WriteKind::Close,
        Deferred::Review { .. } => WriteKind::Review,
        Deferred::StatusComment { .. } => WriteKind::StatusComment,
        Deferred::Reopen { .. } => WriteKind::Reopen,
    }
}

/// A JavaScript `Math.round` of a percentage, as the integer the sentence shows.
#[allow(clippy::cast_possible_truncation)]
fn round(percent: f64) -> i64 {
    (percent + 0.5).floor() as i64
}

pub fn auto_accepted_text(auto: &AutoAccepted) -> String {
    format!(
        "Accepted by the factory: {}, {}/{} met, send-back {} %",
        auto.door,
        auto.criteria_met,
        auto.criteria_total,
        round(auto.send_back_percent)
    )
}

fn comment_label(author: &str, text: &str, files: i64) -> String {
    let words: Vec<&str> = text
        .split(is_js_space)
        .filter(|part| !part.is_empty())
        .collect();
    let text = words.join(" ");
    let excerpt = if utf16_len(&text) > EXCERPT {
        format!("{}…", utf16_prefix(&text, EXCERPT))
    } else {
        text
    };
    let said = if excerpt.is_empty() {
        String::new()
    } else {
        format!(": {excerpt}")
    };
    let files = match files {
        0 => String::new(),
        1 => " (1 file)".to_owned(),
        count => format!(" ({count} files)"),
    };
    format!("Comment by {author}{said}{files}")
}

fn run_of(stage: Stage) -> String {
    let word = stage.as_str();
    let article = if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "An"
    } else {
        "A"
    };
    format!("{article} {word} run")
}

fn closed_label(reason: Closed) -> &'static str {
    match reason {
        Closed::Discarded => "The owner discarded the ticket",
        Closed::ClosedOnForge => "The issue was closed on the forge",
        Closed::Archived => "The ticket was archived",
        Closed::Duplicate | Closed::NotPlanned | Closed::NotABug | Closed::Answered => {
            "The ticket was closed"
        }
    }
}

fn spaced(word: &str) -> String {
    word.replace('-', " ")
}

fn short(sha: &str) -> &str {
    utf16_prefix(sha, 7)
}

fn plural(count: i64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The sentence the Activity shows for an event.
#[allow(clippy::too_many_lines)]
pub fn label_of(event: &AppEvent) -> String {
    match event {
        AppEvent::IntakeAccepted {} => "The issue was accepted and goes to a Brief".to_owned(),
        AppEvent::IntakeAsked { round } => {
            format!("The reporter was asked questions (round {round})")
        }
        AppEvent::ReporterReplied {} => "The reporter replied".to_owned(),
        AppEvent::ReporterReminded {} => {
            "The reporter was reminded of the open questions".to_owned()
        }
        AppEvent::ReporterSilent {} => "The reporter did not answer in time".to_owned(),
        AppEvent::IntakeClosed { reason } => {
            format!("The issue was closed as {}", spaced(reason.as_str()))
        }
        AppEvent::IntakeDisputed {} => {
            "The agent disputes that this is a change to make".to_owned()
        }
        AppEvent::RunStarted { stage, .. } => format!("{} was queued", run_of(*stage)),
        AppEvent::RunFailed { stage, reason, .. } => format!("{} failed: {reason}", run_of(*stage)),
        AppEvent::RunExpired { stage, reason, .. } => {
            format!("{} expired: {reason}", run_of(*stage))
        }
        AppEvent::RunReleased { stage, .. } => format!("{} was released", run_of(*stage)),
        AppEvent::BriefSubmitted { .. } => "A Brief was submitted".to_owned(),
        AppEvent::BriefApproved { by } => match by {
            crate::events::ApprovedBy::Owner => "The owner approved the Brief".to_owned(),
            crate::events::ApprovedBy::Rule => "The Brief was approved by rule".to_owned(),
        },
        AppEvent::BriefChangesRequested { note } => {
            format!("The owner asked for changes to the Brief: {note}")
        }
        AppEvent::BriefDiscarded {} => "The Brief was discarded and the ticket closed".to_owned(),
        AppEvent::BriefRefined { reply, changes, .. } if changes.is_empty() => {
            format!("The factory refined the Brief with the owner: {reply}")
        }
        AppEvent::BriefRefined { reply, changes, .. } => {
            format!(
                "The factory refined the Brief ({}): {reply}",
                changes.join(", ")
            )
        }
        AppEvent::BriefRefineFailed { reason, .. } => {
            format!("The factory could not refine the Brief after the owner's answer: {reason}")
        }
        AppEvent::BuildSubmitted { pr, .. } => {
            format!("A patch was submitted as pull request #{pr}")
        }
        AppEvent::BuildAlreadyDone { by, .. } => {
            format!("The builder found the work already done by {by}")
        }
        AppEvent::TicketDoneElsewhere {} => {
            "The owner closed the ticket as done by other work".to_owned()
        }
        AppEvent::PullAdopted { pr, head_sha, .. } => {
            format!("Pull request #{pr} was adopted at {}", short(head_sha))
        }
        AppEvent::PullConflicted { base, .. } => {
            format!("The pull request conflicts with {base} and needs a rebase")
        }
        AppEvent::PullUpdated { head_sha, .. } => {
            format!("The branch was brought up to date at {}", short(head_sha))
        }
        AppEvent::ChecksFinished { passed: true, .. } => "The checks passed".to_owned(),
        AppEvent::ChecksFinished { passed: false, .. } => "The checks failed".to_owned(),
        AppEvent::ReviewSubmitted { findings: 0, .. } => "The reviewer found nothing".to_owned(),
        AppEvent::ReviewSubmitted { findings, .. } => {
            format!(
                "The reviewer found {}",
                plural(*findings, "finding", "findings")
            )
        }
        AppEvent::VerifyPassed { .. } => "Verification passed".to_owned(),
        AppEvent::VerifyChanges { .. } => "Verification asked for changes".to_owned(),
        AppEvent::ShipMerged { sha } => format!("The pull request was merged ({})", short(sha)),
        AppEvent::ShipDeployed {} => "The change was deployed".to_owned(),
        AppEvent::ShipDeployStalled { reason, checks } => match reason {
            crate::events::StallReason::Failed => {
                format!("A deploy check failed: {}", checks.join(", "))
            }
            crate::events::StallReason::Overdue => {
                format!(
                    "No deploy result arrived in time for: {}",
                    checks.join(", ")
                )
            }
        },
        AppEvent::ResultAccepted { auto: Some(auto) } => auto_accepted_text(auto),
        AppEvent::ResultAccepted { auto: None } => "The owner accepted the Result".to_owned(),
        AppEvent::ResultSentBack { note } => format!("The owner sent the Result back: {note}"),
        AppEvent::ProductionApproved {} => "The owner approved production".to_owned(),
        AppEvent::ProductionHeld {} => "The owner holds production".to_owned(),
        AppEvent::OwnerNote { note } => format!("The owner left a note: {note}"),
        AppEvent::RequestCommented {
            author,
            text,
            files,
            ..
        } => comment_label(author, text, *files),
        AppEvent::RunCommentsDelivered { count: 1, .. } => {
            "A new comment was handed to the agent".to_owned()
        }
        AppEvent::RunCommentsDelivered { count, .. } => {
            format!("{count} new comments were handed to the agent")
        }
        AppEvent::TicketClosed { reason, note: None } => closed_label(*reason).to_owned(),
        AppEvent::TicketClosed {
            reason,
            note: Some(note),
        } => format!("{}: {note}", closed_label(*reason)),
        AppEvent::TicketRestored {} => {
            "The ticket was restored and its stage runs again".to_owned()
        }
        AppEvent::TicketBlocked { reason: None } => "The ticket is unblocked".to_owned(),
        AppEvent::TicketBlocked {
            reason: Some(reason),
        } => format!("Build waits: {reason}"),
        AppEvent::CriteriaDropped { criteria, note } => {
            let note = if note.is_empty() {
                String::new()
            } else {
                format!(": {note}")
            };
            format!("The owner dropped {}{note}", criteria.join(", "))
        }
        AppEvent::VerifyOverridden { .. } => {
            "The owner accepted the patch without a passing verification".to_owned()
        }
        AppEvent::QuestionAsked { reason, .. } => {
            format!(
                "The factory asked the owner a question ({})",
                spaced(reason)
            )
        }
        AppEvent::QuestionAnswered { option } => {
            format!("The owner answered: {}", spaced(option))
        }
        AppEvent::ForgeWriteStarted { kind, .. } => {
            format!("Writing {} to the forge", write_words(*kind))
        }
        AppEvent::ForgeWriteDone { kind, .. } => {
            format!("Wrote {} to the forge", write_words(*kind))
        }
        AppEvent::ForgeWriteFailed { kind, reason, .. } => {
            format!(
                "Writing {} to the forge failed: {reason}",
                write_words(*kind)
            )
        }
        AppEvent::ForgeWriteDeferred { write } => format!(
            "Drafted {}: it is sent when the Product is switched on",
            write_words(deferred_kind(write))
        ),
    }
}
