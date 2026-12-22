use bauherr_core::runs::ask::{compiled_patterns, lint_options};

fn lint(options: &[&str]) -> Result<(), String> {
    let options: Vec<String> = options.iter().map(|option| (*option).to_owned()).collect();
    lint_options(&options).map_err(|error| error.to_string())
}

#[test]
fn every_pattern_compiles() {
    assert_eq!(compiled_patterns(), (4, 1, 7));
}

#[test]
fn options_that_promise_a_stage_move_are_refused() {
    let refused = [
        "Back to Brief",
        "Send this back to the brief",
        "Close the ticket",
        "Discard this ticket",
        "Park the issue",
        "Archive: not needed",
        "close",
    ];
    for option in refused {
        let message = lint(&[option]).unwrap_err();
        assert!(
            message.contains("promises a move an answer cannot make"),
            "{option}: {message}"
        );
    }
}

#[test]
fn options_that_wait_for_another_ticket_are_refused() {
    let refused = [
        "Wait for #12",
        "Waiting on ticket 14",
        "Blocked by PR #7",
        "Hold until issue 9",
        "Start after #5",
        "Wait for 4521",
    ];
    for option in refused {
        let message = lint(&[option]).unwrap_err();
        assert!(
            message.contains("offers waiting for another ticket"),
            "{option}: {message}"
        );
    }
}

#[test]
fn options_that_promise_a_factory_action_are_refused() {
    let refused = [
        "Waive the criterion",
        "Drop criterion C2",
        "Skip C3",
        "Accept anyway",
        "Accept the ticket",
        "Pass this check",
        "Move it to a follow-up",
        "I ticked C1",
        "Done: finished",
    ];
    for option in refused {
        let message = lint(&[option]).unwrap_err();
        assert!(
            message.contains("promises a factory action"),
            "{option}: {message}"
        );
    }
}

#[test]
fn plain_answers_pass() {
    let accepted = [
        "Use the existing helper",
        "Wait for 3 more rounds",
        "Wait for 2026 data",
        "Wait for 500 ms",
        "Keep the closed state",
        "Ship it as is",
        "Disk",
    ];
    for option in accepted {
        assert_eq!(lint(&[option]), Ok(()), "{option}");
    }
}

#[test]
fn the_message_names_the_offending_option_and_a_stage_move_wins() {
    let message = lint(&["Wait for #4", "Back to Brief"]).unwrap_err();
    assert!(
        message.starts_with("Option \"Back to Brief\" promises a move"),
        "{message}"
    );
}
