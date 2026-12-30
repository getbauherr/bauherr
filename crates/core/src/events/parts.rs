use serde_json::Value;

use super::{
    AutoAccepted, CloseReason, Closed, Deferred, Mark, MarkKind, MarkPart, RefineFrom, RefineKind,
    RefinePin, Stage, SuggestedChoice, Suggestion, Target, WriteKind,
};
use crate::limits::read::{Bound, Fields, Reader, Text, is_numbered};

pub(super) const REF_PATTERN: &str =
    "/^(goal|risk|out|mockups|flow|c[1-9][0-9]*|step[1-7]|pin[1-9][0-9]*)$/";
pub(super) const POSITIVE: &[Bound] = &[Bound::Above(0)];
pub(super) const COUNT: &[Bound] = &[Bound::Min(0)];
pub(super) const PERCENT: &[Bound] = &[Bound::Min(0), Bound::Max(100)];

pub(super) const INTAKE_CLOSED: &[(&str, Closed)] = &[
    ("duplicate", Closed::Duplicate),
    ("not-planned", Closed::NotPlanned),
    ("not-a-bug", Closed::NotABug),
    ("answered", Closed::Answered),
];
pub(super) const TICKET_CLOSED: &[(&str, Closed)] = &[
    ("discarded", Closed::Discarded),
    ("closed-on-forge", Closed::ClosedOnForge),
    ("archived", Closed::Archived),
];

/// A reference into the brief: `goal`, `risk`, `out`, `mockups`, `flow`, `c<n>`, `step1` to `step7`, `pin<n>`.
pub fn is_ref(text: &str) -> bool {
    matches!(text, "goal" | "risk" | "out" | "mockups" | "flow")
        || text
            .strip_prefix("step")
            .is_some_and(|step| matches!(step, "1" | "2" | "3" | "4" | "5" | "6" | "7"))
        || is_numbered(text, "pin")
        || is_numbered(text, "c")
}

pub(super) fn id(r: &mut Reader, d: &Fields, key: &str) -> Option<String> {
    r.field(d, key, |r, v| r.text(v, Text::ID))
}

pub(super) fn positive(r: &mut Reader, d: &Fields, key: &str) -> Option<i64> {
    r.field(d, key, |r, v| r.int(v, POSITIVE))
}

pub(super) fn word<T: Copy>(
    r: &mut Reader,
    d: &Fields,
    key: &str,
    options: &[(&str, T)],
) -> Option<T> {
    r.field(d, key, |r, v| r.choice(v, options))
}

#[allow(clippy::option_option)]
pub(super) fn flag(r: &mut Reader, d: &Fields, key: &str) -> Option<Option<bool>> {
    r.field(d, key, |r, v| r.optional(v, Reader::boolean))
}

pub(super) fn reference(r: &mut Reader, value: Option<&Value>) -> Option<String> {
    r.matching(value, Text::ANY, is_ref, REF_PATTERN)
}

pub(super) fn target(r: &mut Reader, d: &Fields) -> Option<Target> {
    r.field(d, "target", |r, v| {
        let d = r.object(v)?;
        let (repo, number) = (id(r, d, "repo"), positive(r, d, "number"));
        Some(Target {
            repo: repo?,
            number: number?,
        })
    })
}

pub fn read_suggestion(r: &mut Reader, value: Option<&Value>) -> Option<Suggestion> {
    let d = r.object(value)?;
    let choice = word(r, d, "choice", SuggestedChoice::WORDS);
    let criteria = r.field(d, "criteria", |r, v| {
        r.optional(v, |r, v| r.texts(v, 1, None, Text::ID))
    });
    Some(Suggestion {
        choice: choice?,
        criteria: criteria?,
    })
}

pub fn read_mark(r: &mut Reader, value: Option<&Value>) -> Option<Mark> {
    let d = r.object(value)?;
    let part = word(r, d, "part", MarkPart::WORDS);
    let reference = r.field(d, "ref", |r, v| r.text(v, Text::FILLED));
    let kind = word(r, d, "kind", MarkKind::WORDS);
    let old = r.field(d, "old", |r, v| r.optional(v, |r, v| r.text(v, Text::ANY)));
    Some(Mark {
        part: part?,
        reference: reference?,
        kind: kind?,
        old: old?,
    })
}

pub(super) fn pin(r: &mut Reader, value: Option<&Value>) -> Option<RefinePin> {
    let d = r.object(value)?;
    let (number, attachment) = (positive(r, d, "n"), positive(r, d, "attachment"));
    let left = r.field(d, "x", |r, v| r.number(v, PERCENT));
    let top = r.field(d, "y", |r, v| r.number(v, PERCENT));
    Some(RefinePin {
        n: number?,
        attachment: attachment?,
        x: left?,
        y: top?,
    })
}

pub(super) fn refine_from(r: &mut Reader, d: &Fields) -> Option<RefineFrom> {
    r.field(d, "from", |r, v| {
        let d = r.object(v)?;
        let kind = word(r, d, "kind", RefineKind::WORDS);
        let text = id(r, d, "text");
        let decision_id = r.field(d, "decisionId", |r, v| {
            r.optional(v, |r, v| r.text(v, Text::ID))
        });
        let reference = r.field(d, "ref", |r, v| r.optional(v, reference));
        let pin = r.field(d, "pin", |r, v| r.optional(v, pin));
        Some(RefineFrom {
            kind: kind?,
            text: text?,
            decision_id: decision_id?,
            reference: reference?,
            pin: pin?,
        })
    })
}

pub(super) fn auto_accepted(r: &mut Reader, value: Option<&Value>) -> Option<AutoAccepted> {
    let d = r.object(value)?;
    let door = word(r, d, "door", &[(AutoAccepted::DOOR, AutoAccepted::DOOR)]);
    let criteria_met = r.field(d, "criteriaMet", |r, v| r.int(v, &[Bound::Min(1)]));
    let criteria_total = r.field(d, "criteriaTotal", |r, v| r.int(v, &[Bound::Min(1)]));
    let checks = word(
        r,
        d,
        "checks",
        &[(AutoAccepted::CHECKS, AutoAccepted::CHECKS)],
    );
    let send_back_percent = r.field(d, "sendBackPercent", |r, v| r.number(v, PERCENT));
    let max_send_back_percent = r.field(d, "maxSendBackPercent", |r, v| r.number(v, PERCENT));
    Some(AutoAccepted {
        door: door?,
        criteria_met: criteria_met?,
        criteria_total: criteria_total?,
        checks: checks?,
        send_back_percent: send_back_percent?,
        max_send_back_percent: max_send_back_percent?,
    })
}

pub(super) fn deferred(r: &mut Reader, d: &Fields) -> Option<Deferred> {
    const KINDS: [&str; 5] = ["question", "close", "review", "status-comment", "reopen"];
    let kind = d
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| KINDS.contains(kind));
    let Some(kind) = kind else {
        let expected: Vec<String> = KINDS.iter().map(|kind| format!("'{kind}'")).collect();
        r.issue_at(
            &["kind"],
            format!(
                "Invalid discriminator value. Expected {}",
                expected.join(" | ")
            ),
        );
        return None;
    };
    let target = target(r, d);
    Some(match kind {
        "question" | "review" => {
            let (body, held) = (id(r, d, "body"), flag(r, d, "held"));
            let (target, body, held) = (target?, body?, held?);
            if kind == "question" {
                Deferred::Question { target, body, held }
            } else {
                Deferred::Review { target, body, held }
            }
        }
        "close" => {
            let (reason, held) = (word(r, d, "reason", CloseReason::WORDS), flag(r, d, "held"));
            Deferred::Close {
                target: target?,
                reason: reason?,
                held: held?,
            }
        }
        "status-comment" => {
            let held = flag(r, d, "held");
            Deferred::StatusComment {
                target: target?,
                held: held?,
            }
        }
        _ => {
            let held = flag(r, d, "held");
            Deferred::Reopen {
                target: target?,
                held: held?,
            }
        }
    })
}

pub(super) fn stage(r: &mut Reader, d: &Fields) -> Option<Stage> {
    word(r, d, "stage", Stage::WORDS)
}

pub(super) fn write(r: &mut Reader, d: &Fields) -> (Option<WriteKind>, Option<Target>) {
    (word(r, d, "kind", WriteKind::WORDS), target(r, d))
}
