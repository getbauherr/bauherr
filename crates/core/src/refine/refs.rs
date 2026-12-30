use crate::events::MarkPart;

/// The grammar of a reference into the Brief, as the JavaScript pattern.
pub const REF_PATTERN: &str =
    "/^(goal|risk|out|mockups|flow|c[1-9][0-9]*|step[1-7]|pin[1-9][0-9]*)$/";

pub fn ref_label(reference: &str) -> String {
    let fixed = match reference {
        "goal" => Some("Goal"),
        "risk" => Some("Risk"),
        "out" => Some("Out of scope"),
        "mockups" => Some("Mockup"),
        "flow" => Some("Flow"),
        _ => None,
    };
    if let Some(label) = fixed {
        label.to_owned()
    } else if let Some(number) = reference.strip_prefix("step") {
        format!("Plan step {number}")
    } else if let Some(number) = reference.strip_prefix("pin") {
        format!("Mockup, pin {number}")
    } else {
        reference.to_uppercase()
    }
}

pub fn part_of(reference: &str) -> MarkPart {
    if reference.starts_with("step") {
        MarkPart::Plan
    } else if reference.starts_with("pin") {
        MarkPart::Mockups
    } else if reference.starts_with('c') {
        MarkPart::Criteria
    } else {
        MarkPart::from_word(reference).unwrap_or(MarkPart::Goal)
    }
}

pub fn step_ref(position: usize) -> String {
    format!("step{position}")
}

/// The reference a mark shows: a removed item of the plan names its old step, one of the outline names `out`.
pub fn display_ref(part: MarkPart, reference: &str) -> String {
    let Some(original) = reference.split("-removed-").nth(1) else {
        return reference.to_owned();
    };
    if part == MarkPart::Plan {
        match original.trim() {
            "" => "step0".to_owned(),
            digits => digits
                .parse::<i64>()
                .map_or_else(|_| "stepNaN".to_owned(), |number| format!("step{number}")),
        }
    } else {
        "out".to_owned()
    }
}
