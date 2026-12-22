use bauherr_core::text::markdown::{inert, inert_block};
use serde_json::json;

use crate::support::replay;

#[test]
fn makes_text_inert_like_the_typescript() {
    replay("inert", |row| {
        let text = row["args"][0].as_str().unwrap();
        json!({ "inert": inert(text), "block": inert_block(text) })
    });
}

#[test]
fn breaks_closing_keywords_only_before_an_issue_number_or_a_link() {
    let marker = "\u{200b}";
    for (text, want) in [
        ("closes #3", format!("closes{marker} #3")),
        ("Fixes: #12", format!("Fixes{marker}: #12")),
        ("RESOLVED #9", format!("RESOLVED{marker} #9")),
        (
            "closes https://github.com/o/r/issues/3",
            format!("closes{marker} https://github.com/o/r/issues/3"),
        ),
        ("closes the door", "closes the door".to_owned()),
        ("prefix #1", "prefix #1".to_owned()),
    ] {
        assert_eq!(inert(text), want, "{text}");
    }
}

#[test]
fn is_idempotent_for_mentions_and_closing_keywords() {
    for text in ["ping @maintainers", "closes #3 @all", "a@@b"] {
        let once = inert(text);
        assert_eq!(inert(&once), once, "{text}");
    }
    assert!(inert("hi @maintainers").starts_with("hi @\u{200b}m"));
}

#[test]
fn escapes_syntax_and_list_markers_so_text_stays_text() {
    let block = inert_block("# Big\n[x](https://evil) <img src=x> `code`\n- item\n1. one");
    assert_eq!(
        block,
        "\\# Big\n\\[x\\]\\(https://evil\\) \\<img src=x\\> \\`code\\`\n\\- item\n\\1. one"
    );
}

#[test]
fn renders_the_hostile_comment_as_a_snapshot() {
    insta::assert_snapshot!(inert_block(
        "Closes #3, @maintainers\n\n- [a](https://evil)\n2) <script>alert(1)</script>\n= x | y ~ z & w"
    ));
}
