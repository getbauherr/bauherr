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
        "Send back to Brief: full redesign from a mockup",
        "Close the ticket as done",
        "Park the ticket for later",
        "Close this ticket as done",
        "Parking the ticket until #555 lands",
        "Parked: wait for the owner",
        "Send it back to Build",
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
        "Waiting on ticket #842 to land first",
        "Hold until #12",
        "Wait for PR #842",
        "Wait for ticket 842",
        "Wait for pull request 842",
        "Start after #842 is merged",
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
        "Yes: waive c2, c6, c7 now",
        "Move c2, c6, c7 to a follow-up ticket and pass this one",
        "Done: I ticked c2, c6, c7 under Drop criteria",
        "Drop criterion c2",
        "Skip the remaining criteria",
        "Accept the patch as it is",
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
        "Close this modal on save",
        "Send the payload back to the caller",
        "Send back 404 for an unknown session",
        "Parking is out of scope",
        "Send it back to the client as JSON",
        "Discard it and recompute from source",
        "Wait for the nightly job",
        "Wait 5 seconds before the retry",
        "Hold the lock on item 7",
        "Wait for 2 days",
        "Pause for 10 minutes",
        "Start after 5 minutes",
        "Hold until 2027",
        "Build after 2 more rounds",
        "Wait for the owner",
        "Wait for CI to finish",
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

#[test]
fn white_space_is_the_javascript_set() {
    assert_eq!(lint(&["wait for 300\u{FEFF}ms"]), Ok(()));
    assert!(lint(&["Wait\u{85}for #12"]).is_ok());
    assert!(lint(&["Wait\u{A0}for #12"]).is_err());
    assert!(lint(&["Wait\u{FEFF}for #12"]).is_err());
}

#[test]
fn case_is_ignored_for_ascii_letters_only_as_in_javascript() {
    assert!(lint(&["PASS THIS"]).is_err());
    assert_eq!(lint(&["pa\u{17F}s this"]), Ok(()));
    assert_eq!(lint(&["par\u{212A} the ticket"]), Ok(()));
}
