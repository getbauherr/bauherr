use super::context::MAX_DECISIONS;
use super::output::{NextQuestion, RefineOutput};
use super::patch::{PatchRefused, apply_brief_patch, changes_of, refs_of};
use crate::events::{AppEvent, Mark, RefineFrom, RefineStatus};
use crate::limits::{js_trim, utf16_prefix};
use crate::record::guard::RecordPatch;
use crate::record::schema::{Decision, DecisionOption, TicketRecord};

const OPTION_IDS: [&str; 4] = ["a", "b", "c", "d"];

fn question_of(decisions: &[Decision], next: &NextQuestion) -> Decision {
    let top = decisions
        .iter()
        .map(|decision| decision.id[1..].parse::<u64>().unwrap_or(0))
        .max()
        .unwrap_or(0);
    let option_id = |index: usize| {
        OPTION_IDS
            .get(index)
            .map_or_else(|| format!("o{index}"), ToString::to_string)
    };
    let recommended = usize::try_from(next.recommended)
        .ok()
        .and_then(|number| number.checked_sub(1))
        .and_then(|index| OPTION_IDS.get(index))
        .unwrap_or(&"a");
    Decision {
        id: format!("d{}", top + 1),
        question: next.question.clone(),
        options: next
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| DecisionOption {
                id: option_id(index),
                label: option.label.clone(),
                preview: option.detail.clone(),
            })
            .collect(),
        recommended: (*recommended).to_owned(),
        answer: None,
        text: None,
        part: Some(next.reference.clone()),
        why: Some(next.why.clone()),
        by: None,
        at: None,
    }
}

/// What a turn leaves of the model's status: `asked` is the new decision, when one was added.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub status: RefineStatus,
    pub asked: Option<Decision>,
}

/// At most one question is open at a time and at most 12 are ever asked; a question that cannot be added turns the
/// status to `done`.
pub fn settle(decisions: &[Decision], out: &RefineOutput) -> Settled {
    if out.status != RefineStatus::Ask {
        return Settled {
            status: out.status,
            asked: None,
        };
    }
    if decisions.iter().any(|decision| decision.answer.is_none()) {
        return Settled {
            status: RefineStatus::Ask,
            asked: None,
        };
    }
    match &out.next {
        Some(next) if decisions.len() < MAX_DECISIONS => Settled {
            status: RefineStatus::Ask,
            asked: Some(question_of(decisions, next)),
        },
        _ => Settled {
            status: RefineStatus::Done,
            asked: None,
        },
    }
}

/// The reason a failed turn is stored with: at most 300 characters, never empty.
pub fn failure_reason(reason: &str) -> String {
    if js_trim(reason).is_empty() {
        "unknown error".to_owned()
    } else {
        utf16_prefix(reason, 300).to_owned()
    }
}

/// Everything one successful turn changes: the record fields, the new mockup page and the `brief.refined` event.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnPlan {
    pub fields: RecordPatch,
    pub status: RefineStatus,
    pub mockup_html: Option<String>,
    from: RefineFrom,
    reply: String,
    topics: Vec<String>,
    refs: Vec<String>,
    marks: Vec<Mark>,
    asked: Option<String>,
}

impl TurnPlan {
    /// The event of the turn; `mockup` is the attachment stored for `mockup_html`.
    pub fn event(&self, mockup: Option<i64>) -> AppEvent {
        AppEvent::BriefRefined {
            from: self.from.clone(),
            reply: self.reply.clone(),
            status: self.status,
            topics: self.topics.clone(),
            refs: self.refs.clone(),
            marks: self.marks.clone(),
            changes: changes_of(&self.marks),
            asked: self.asked.clone(),
            mockup,
        }
    }
}

fn refs_for(from: &RefineFrom, out: &RefineOutput, marks: &[Mark]) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    let pin = from.pin.iter().map(|pin| format!("pin{}", pin.n));
    for reference in pin.chain(out.refs.iter().cloned()).chain(refs_of(marks)) {
        if !refs.contains(&reference) {
            refs.push(reference);
        }
    }
    refs.truncate(6);
    refs
}

/// Applies the model's output to the current record. `can_mockup` says whether the patch may bring a mockup.
pub fn plan_turn(
    record: &TicketRecord,
    from: &RefineFrom,
    out: &RefineOutput,
    can_mockup: bool,
) -> Result<TurnPlan, PatchRefused> {
    let patch = if can_mockup {
        out.patch.clone()
    } else {
        out.patch.clone().without_mockup()
    };
    let applied = apply_brief_patch(record, &patch)?;
    let settled = settle(&record.decisions, out);
    let mut fields = applied.fields;
    if let Some(asked) = &settled.asked {
        let mut decisions = record.decisions.clone();
        decisions.push(asked.clone());
        fields.decisions = Some(decisions);
    }
    let done = settled.status == RefineStatus::Done;
    Ok(TurnPlan {
        refs: refs_for(from, out, &applied.marks),
        mockup_html: applied.mockup,
        from: from.clone(),
        reply: out.reply.clone(),
        topics: if done { Vec::new() } else { out.topics.clone() },
        marks: applied.marks,
        asked: settled.asked.map(|decision| decision.id),
        fields,
        status: settled.status,
    })
}
