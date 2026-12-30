#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_server::conversations::store::ConversationMessage;
use bauherr_server::state::{ChatRole, ChatTurn};
use bauherr_server::steer::{ANSWER, COMMENT_TO_AGENT, SteerReply, parse_reply, turns_of};
use chrono::Utc;

fn reply(say: &str, tool: &str, note: Option<&str>, criteria: Option<&[&str]>) -> SteerReply {
    SteerReply {
        say: say.to_owned(),
        tool: tool.to_owned(),
        note: note.map(str::to_owned),
        criteria: criteria.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect()),
    }
}

#[test]
fn a_reply_is_read_from_the_first_brace_to_the_last_and_anything_else_is_a_plain_answer() {
    let cases = [
        (
            r#"{"say":"Hi","tool":"answer"}"#,
            reply("Hi", ANSWER, None, None),
        ),
        (r"{}", reply("", ANSWER, None, None)),
        (
            "Sure: ```json\n{\"say\":\" Hi \",\"tool\":\" approve \",\"note\":\" n \",\"criteria\":[\" c1 \"]}\n```",
            reply("Hi", "approve", Some("n"), Some(&["c1"])),
        ),
        (
            r#"{"tool":"comment_to_agent","note":"go","extra":1}"#,
            reply("", COMMENT_TO_AGENT, Some("go"), None),
        ),
        (r#"{"note":""}"#, reply("", ANSWER, Some(""), None)),
        (
            "  It asked twice.  ",
            reply("It asked twice.", ANSWER, None, None),
        ),
        (r#"{"say": 3}"#, reply(r#"{"say": 3}"#, ANSWER, None, None)),
        (
            r#"{"tool": ""}"#,
            reply(r#"{"tool": ""}"#, ANSWER, None, None),
        ),
        (
            r#"{"criteria": ["c1", ""]}"#,
            reply(r#"{"criteria": ["c1", ""]}"#, ANSWER, None, None),
        ),
        ("} then {", reply("} then {", ANSWER, None, None)),
        ("{not json}", reply("{not json}", ANSWER, None, None)),
        ("[1]", reply("[1]", ANSWER, None, None)),
    ];
    for (raw, expected) in cases {
        assert_eq!(parse_reply(raw), expected, "{raw}");
    }
}

#[test]
fn limits_of_a_reply_are_kept() {
    let long = "x".repeat(1501);
    let too_long = format!(r#"{{"say":"{long}"}}"#);
    let plain = parse_reply(&too_long);
    assert_eq!((plain.say.len(), plain.tool.as_str()), (1500, ANSWER));
    assert!(plain.say.starts_with("{\"say\""));

    let note = "n".repeat(1001);
    let noted = parse_reply(&format!(r#"{{"say":"ok","note":"{note}"}}"#));
    assert_eq!(noted.note, None);
    assert!(noted.say.starts_with("{\"say\""));

    let fits = parse_reply(&format!(
        r#"{{"say":"{}","note":"{}"}}"#,
        "s".repeat(1500),
        "n".repeat(1000)
    ));
    assert_eq!(
        (fits.say.len(), fits.note.map(|n| n.len())),
        (1500, Some(1000))
    );
}

fn said(role: &str, text: &str) -> ConversationMessage {
    ConversationMessage {
        id: 0,
        role: role.to_owned(),
        text: text.to_owned(),
        created_at: Utc::now(),
        files: Vec::new(),
    }
}

fn turn(role: ChatRole, content: &str) -> ChatTurn {
    ChatTurn {
        role,
        content: content.to_owned(),
    }
}

#[test]
fn the_history_is_cut_to_six_starts_with_the_owner_and_joins_turns_of_one_role() {
    let nothing = turns_of(&[], "hi");
    assert_eq!(nothing, [turn(ChatRole::User, "hi")]);

    let history: Vec<ConversationMessage> = (1..=8)
        .map(|n| {
            said(
                if n % 2 == 1 { "user" } else { "assistant" },
                &format!("m{n}"),
            )
        })
        .collect();
    let turns = turns_of(&history, "now");
    let expected: Vec<ChatTurn> = ["m3", "m4", "m5", "m6", "m7", "m8", "now"]
        .iter()
        .enumerate()
        .map(|(at, text)| {
            turn(
                if at % 2 == 0 {
                    ChatRole::User
                } else {
                    ChatRole::Assistant
                },
                text,
            )
        })
        .collect();
    assert_eq!(turns, expected);

    let uneven = [
        said("assistant", "a1"),
        said("user", "u1"),
        said("user", "u2"),
        said("assistant", "a2"),
    ];
    assert_eq!(
        turns_of(&uneven, "now"),
        [
            turn(ChatRole::User, "u1\nu2"),
            turn(ChatRole::Assistant, "a2"),
            turn(ChatRole::User, "now"),
        ]
    );
}
