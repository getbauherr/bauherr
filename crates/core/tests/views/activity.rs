use bauherr_core::views::activity::activity_of;
use serde_json::json;

use crate::support::{ev, logged};

fn labels(events: &[(&str, serde_json::Value)]) -> Vec<String> {
    let logged: Vec<_> = events
        .iter()
        .enumerate()
        .map(|(index, (kind, data))| {
            logged(i64::try_from(index).unwrap() + 1, ev(kind, data.clone()))
        })
        .collect();
    activity_of(&logged)
        .into_iter()
        .map(|view| view.label)
        .collect()
}

#[test]
fn an_agent_option_and_its_comment_share_one_line() {
    assert_eq!(
        labels(&[
            ("question.answered", json!({ "option": "a" })),
            (
                "owner.note",
                json!({ "note": "Question: Which?\nAnswer: a\nkeep it small" })
            ),
        ]),
        ["The owner answered: a. Comment: keep it small"]
    );
}

#[test]
fn an_agent_option_without_a_comment_is_the_answer_alone() {
    assert_eq!(
        labels(&[
            ("question.answered", json!({ "option": "a" })),
            (
                "owner.note",
                json!({ "note": "Question: Which?\nAnswer: a" })
            ),
        ]),
        ["The owner answered: a"]
    );
}

#[test]
fn the_free_answer_is_in_the_owner_words() {
    assert_eq!(
        labels(&[
            ("question.answered", json!({ "option": "own-answer" })),
            (
                "owner.note",
                json!({ "note": "Question: Which?\nAnswer: use a queue\nnot a cron" })
            ),
        ]),
        ["The owner answered in their own words: use a queue\nnot a cron"]
    );
}

#[test]
fn the_comment_of_any_other_choice_goes_behind_the_choice() {
    assert_eq!(
        labels(&[
            ("brief.approved", json!({ "by": "owner" })),
            ("owner.note", json!({ "note": "Mind the migration." })),
        ]),
        ["The owner approved the Brief. Comment: Mind the migration."]
    );
    assert_eq!(
        labels(&[
            ("question.answered", json!({ "option": "discard" })),
            ("owner.note", json!({ "note": "No longer needed" })),
            ("ticket.closed", json!({ "reason": "discarded" })),
        ]),
        [
            "The owner answered: discard. Comment: No longer needed",
            "The owner discarded the ticket"
        ]
    );
}

#[test]
fn a_change_request_after_an_approval_is_a_send_back_to_brief() {
    assert_eq!(
        labels(&[
            ("brief.submitted", json!({ "runId": "1" })),
            ("brief.changes-requested", json!({ "note": "shorter" })),
            ("brief.submitted", json!({ "runId": "2" })),
            ("brief.approved", json!({ "by": "owner" })),
            ("brief.changes-requested", json!({ "note": "redo it" })),
        ]),
        [
            "A Brief was submitted",
            "The owner asked for changes to the Brief: shorter",
            "A Brief was submitted",
            "The owner approved the Brief",
            "Sent back to Brief: redo it"
        ]
    );
}

#[test]
fn a_view_carries_the_mark_the_time_and_the_stage_it_enters() {
    let events = [logged(3, ev("brief.approved", json!({ "by": "owner" })))];
    let views = activity_of(&events);
    insta::assert_snapshot!(serde_json::to_string_pretty(&views).unwrap());
}
