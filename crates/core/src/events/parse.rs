use serde_json::Value;

use super::parts::{
    COUNT, INTAKE_CLOSED, POSITIVE, TICKET_CLOSED, auto_accepted, deferred, flag, id, positive,
    read_mark, read_suggestion, reference, refine_from, stage, word, write,
};
use super::{AppEvent, ApprovedBy, CommentRole, EventError, EventType, RefineStatus, StallReason};
use crate::limits::read::{Fields, Issue, Reader, Text};

#[allow(clippy::too_many_lines)]
fn read(r: &mut Reader, kind: EventType, d: &Fields) -> Option<AppEvent> {
    use AppEvent as E;
    use EventType as T;
    Some(match kind {
        T::IntakeAccepted => E::IntakeAccepted {},
        T::IntakeAsked => E::IntakeAsked {
            round: positive(r, d, "round")?,
        },
        T::ReporterReplied => E::ReporterReplied {},
        T::ReporterReminded => E::ReporterReminded {},
        T::ReporterSilent => E::ReporterSilent {},
        T::IntakeClosed => E::IntakeClosed {
            reason: word(r, d, "reason", INTAKE_CLOSED)?,
        },
        T::IntakeDisputed => E::IntakeDisputed {},
        T::RunStarted => {
            let (stage, run_id, fingerprint) =
                (stage(r, d), id(r, d, "runId"), id(r, d, "fingerprint"));
            E::RunStarted {
                stage: stage?,
                run_id: run_id?,
                fingerprint: fingerprint?,
            }
        }
        T::RunFailed => {
            let (stage, run_id, reason) = (stage(r, d), id(r, d, "runId"), id(r, d, "reason"));
            E::RunFailed {
                stage: stage?,
                run_id: run_id?,
                reason: reason?,
            }
        }
        T::RunReleased => {
            let (stage, run_id) = (stage(r, d), id(r, d, "runId"));
            E::RunReleased {
                stage: stage?,
                run_id: run_id?,
            }
        }
        T::RunExpired => {
            let (stage, run_id, reason) = (stage(r, d), id(r, d, "runId"), id(r, d, "reason"));
            E::RunExpired {
                stage: stage?,
                run_id: run_id?,
                reason: reason?,
            }
        }
        T::BriefSubmitted => E::BriefSubmitted {
            run_id: id(r, d, "runId")?,
        },
        T::BriefApproved => E::BriefApproved {
            by: word(r, d, "by", ApprovedBy::WORDS)?,
        },
        T::BriefChangesRequested => E::BriefChangesRequested {
            note: id(r, d, "note")?,
        },
        T::BriefDiscarded => E::BriefDiscarded {},
        T::BriefRefined => {
            let from = refine_from(r, d);
            let reply = r.field(d, "reply", |r, v| r.text(v, Text::FILLED));
            let status = word(r, d, "status", RefineStatus::WORDS);
            let topics = r.field(d, "topics", |r, v| r.texts(v, 0, None, Text::ANY));
            let refs = r.field(d, "refs", |r, v| r.list(v, 0, None, reference));
            let marks = r.field(d, "marks", |r, v| r.list(v, 0, None, read_mark));
            let changes = r.field(d, "changes", |r, v| r.texts(v, 0, None, Text::ANY));
            let asked = r.field(d, "asked", |r, v| r.optional(v, |r, v| r.text(v, Text::ID)));
            let mockup = r.field(d, "mockup", |r, v| r.optional(v, |r, v| r.int(v, POSITIVE)));
            E::BriefRefined {
                from: from?,
                reply: reply?,
                status: status?,
                topics: topics?,
                refs: refs?,
                marks: marks?,
                changes: changes?,
                asked: asked?,
                mockup: mockup?,
            }
        }
        T::BriefRefineFailed => {
            let (from, reason, unreachable) = (
                refine_from(r, d),
                id(r, d, "reason"),
                flag(r, d, "unreachable"),
            );
            E::BriefRefineFailed {
                from: from?,
                reason: reason?,
                unreachable: unreachable?,
            }
        }
        T::BuildSubmitted => {
            let (run_id, patch_id, head_sha, pr) = (
                id(r, d, "runId"),
                id(r, d, "patchId"),
                id(r, d, "headSha"),
                positive(r, d, "pr"),
            );
            E::BuildSubmitted {
                run_id: run_id?,
                patch_id: patch_id?,
                head_sha: head_sha?,
                pr: pr?,
            }
        }
        T::BuildAlreadyDone => {
            let (run_id, by, evidence) = (id(r, d, "runId"), id(r, d, "by"), id(r, d, "evidence"));
            E::BuildAlreadyDone {
                run_id: run_id?,
                by: by?,
                evidence: evidence?,
            }
        }
        T::TicketDoneElsewhere => E::TicketDoneElsewhere {},
        T::PullAdopted => {
            let (pr, head_sha, patch_id) = (
                positive(r, d, "pr"),
                id(r, d, "headSha"),
                id(r, d, "patchId"),
            );
            E::PullAdopted {
                pr: pr?,
                head_sha: head_sha?,
                patch_id: patch_id?,
            }
        }
        T::PullConflicted => {
            let (patch_id, base) = (id(r, d, "patchId"), id(r, d, "base"));
            E::PullConflicted {
                patch_id: patch_id?,
                base: base?,
            }
        }
        T::PullUpdated => {
            let (patch_id, head_sha) = (id(r, d, "patchId"), id(r, d, "headSha"));
            E::PullUpdated {
                patch_id: patch_id?,
                head_sha: head_sha?,
            }
        }
        T::ChecksFinished => {
            let (patch_id, passed) = (id(r, d, "patchId"), r.field(d, "passed", Reader::boolean));
            E::ChecksFinished {
                patch_id: patch_id?,
                passed: passed?,
            }
        }
        T::ReviewSubmitted => {
            let (run_id, patch_id, head_sha) =
                (id(r, d, "runId"), id(r, d, "patchId"), id(r, d, "headSha"));
            let findings = r.field(d, "findings", |r, v| r.int(v, COUNT));
            E::ReviewSubmitted {
                run_id: run_id?,
                patch_id: patch_id?,
                head_sha: head_sha?,
                findings: findings?,
            }
        }
        T::VerifyPassed => {
            let (run_id, patch_id, head_sha) =
                (id(r, d, "runId"), id(r, d, "patchId"), id(r, d, "headSha"));
            E::VerifyPassed {
                run_id: run_id?,
                patch_id: patch_id?,
                head_sha: head_sha?,
            }
        }
        T::VerifyChanges => {
            let (run_id, patch_id) = (id(r, d, "runId"), id(r, d, "patchId"));
            E::VerifyChanges {
                run_id: run_id?,
                patch_id: patch_id?,
            }
        }
        T::ShipMerged => E::ShipMerged {
            sha: id(r, d, "sha")?,
        },
        T::ShipDeployed => E::ShipDeployed {},
        T::ShipDeployStalled => {
            let reason = word(r, d, "reason", StallReason::WORDS);
            let checks = r.field(d, "checks", |r, v| r.texts(v, 0, None, Text::ID));
            E::ShipDeployStalled {
                reason: reason?,
                checks: checks?,
            }
        }
        T::ResultAccepted => E::ResultAccepted {
            auto: r.field(d, "auto", |r, v| r.optional(v, auto_accepted))?,
        },
        T::ResultSentBack => E::ResultSentBack {
            note: id(r, d, "note")?,
        },
        T::ProductionApproved => E::ProductionApproved {},
        T::ProductionHeld => E::ProductionHeld {},
        T::OwnerNote => E::OwnerNote {
            note: id(r, d, "note")?,
        },
        T::RequestCommented => {
            let (message_id, author) = (positive(r, d, "messageId"), id(r, d, "author"));
            let role = word(r, d, "role", CommentRole::WORDS);
            let text = r.field(d, "text", |r, v| r.text(v, Text::ANY));
            let files = r.field(d, "files", |r, v| r.int(v, COUNT));
            E::RequestCommented {
                message_id: message_id?,
                author: author?,
                role: role?,
                text: text?,
                files: files?,
            }
        }
        T::RunCommentsDelivered => {
            let (run_id, through, count) = (
                id(r, d, "runId"),
                positive(r, d, "through"),
                positive(r, d, "count"),
            );
            E::RunCommentsDelivered {
                run_id: run_id?,
                through: through?,
                count: count?,
            }
        }
        T::TicketClosed => {
            let reason = word(r, d, "reason", TICKET_CLOSED);
            let note = r.field(d, "note", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::FILLED))
            });
            E::TicketClosed {
                reason: reason?,
                note: note?,
            }
        }
        T::TicketRestored => E::TicketRestored {},
        T::TicketBlocked => E::TicketBlocked {
            reason: r.field(d, "reason", |r, v| {
                r.nullable(v, |r, v| r.text(v, Text::FILLED))
            })?,
        },
        T::CriteriaDropped => {
            let criteria = r.field(d, "criteria", |r, v| r.texts(v, 1, None, Text::ID));
            let note = r.field(d, "note", |r, v| r.text(v, Text::ANY));
            E::CriteriaDropped {
                criteria: criteria?,
                note: note?,
            }
        }
        T::VerifyOverridden => {
            let (patch_id, head_sha) = (id(r, d, "patchId"), id(r, d, "headSha"));
            E::VerifyOverridden {
                patch_id: patch_id?,
                head_sha: head_sha?,
            }
        }
        T::QuestionAsked => {
            let reason = id(r, d, "reason");
            let options = r.field(d, "options", |r, v| r.texts(v, 2, Some(4), Text::ID));
            let text = r.field(d, "text", |r, v| {
                r.optional(v, |r, v| r.text(v, Text::ID.max(200)))
            });
            let suggestion = r.field(d, "suggestion", |r, v| r.optional(v, read_suggestion));
            E::QuestionAsked {
                reason: reason?,
                options: options?,
                text: text?,
                suggestion: suggestion?,
            }
        }
        T::QuestionAnswered => E::QuestionAnswered {
            option: id(r, d, "option")?,
        },
        T::ForgeWriteStarted => {
            let (kind, target) = write(r, d);
            E::ForgeWriteStarted {
                kind: kind?,
                target: target?,
            }
        }
        T::ForgeWriteDone => {
            let (kind, target) = write(r, d);
            E::ForgeWriteDone {
                kind: kind?,
                target: target?,
            }
        }
        T::ForgeWriteFailed => {
            let ((kind, target), reason) = (write(r, d), id(r, d, "reason"));
            E::ForgeWriteFailed {
                kind: kind?,
                target: target?,
                reason: reason?,
            }
        }
        T::ForgeWriteDeferred => E::ForgeWriteDeferred {
            write: deferred(r, d)?,
        },
    })
}

/// Reads a stored `{type, data}` pair as strictly as it was written: unknown keys are dropped,
/// every limit holds, retired event types still read.
pub fn parse_event(kind: &str, data: Option<&Value>) -> Result<AppEvent, EventError> {
    let Some(kind) = EventType::from_word(kind) else {
        let expected: Vec<String> = EventType::WORDS
            .iter()
            .map(|(word, _)| format!("'{word}'"))
            .collect();
        let message = format!(
            "Invalid discriminator value. Expected {}",
            expected.join(" | ")
        );
        return Err(EventError {
            issues: vec![Issue {
                path: vec!["type".to_owned()],
                message,
            }],
        });
    };
    let mut reader = Reader::within("data");
    let event = reader
        .object(data)
        .and_then(|fields| read(&mut reader, kind, fields));
    reader.finish(event).map_err(|issues| EventError { issues })
}
