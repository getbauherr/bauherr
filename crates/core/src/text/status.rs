use crate::events::Stage;
use crate::record::schema::{CriterionStatus, TicketRecord};

pub use crate::fold::conflict_note;

/// What the status comment on a Ticket's issue is drawn from.
pub struct StatusInput<'a> {
    pub record: &'a TicketRecord,
    pub stage: Stage,
    pub pr: Option<i64>,
    pub changed_at: Option<&'a str>,
    pub conflict: Option<&'a str>,
}

fn path(current: Stage) -> String {
    Stage::WORDS
        .iter()
        .map(|(name, stage)| {
            if *stage == current {
                format!("**{name}**")
            } else {
                (*name).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" › ")
}

/// The markdown of the status comment: goal, stage path, criteria met, pull request, last change.
pub fn render_status(input: &StatusInput) -> String {
    let record = input.record;
    let met = record
        .criteria
        .iter()
        .filter(|criterion| criterion.status == CriterionStatus::Met)
        .count();
    let goal = if record.goal.is_empty() {
        "not written yet"
    } else {
        &record.goal
    };
    let pr = input
        .pr
        .map_or_else(|| "none yet".to_owned(), |number| format!("#{number}"));
    let mut lines = vec![
        format!("**Goal:** {goal}"),
        format!("**Stage:** {}", path(input.stage)),
        format!("**Criteria:** {met} of {} met", record.criteria.len()),
        format!("**Pull request:** {pr}"),
        format!(
            "**Last change:** {}",
            input.changed_at.unwrap_or("none yet")
        ),
    ];
    if let Some(base) = input.conflict {
        lines.push(format!(
            "**Waiting on the author:** the branch conflicts with {base}."
        ));
    }
    lines.join("\n\n")
}
