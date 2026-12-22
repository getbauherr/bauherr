//! Text conventions shared by the drivers: closing keywords in a pull request body and the relations block of an issue body.

use std::collections::BTreeSet;

const RELATIONS_START: &str = "<!-- bauherr:relations -->";
const RELATIONS_END: &str = "<!-- /bauherr:relations -->";

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Length of the closing keyword at the start of `text` (`close[sd]?`, `fix(e[sd])?`, `resolve[sd]?`), case-insensitive.
fn keyword_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let starts = |word: &str| {
        bytes
            .get(..word.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(word.as_bytes()))
    };
    let tail = |at: usize, set: &[u8]| {
        bytes
            .get(at)
            .is_some_and(|b| set.contains(&b.to_ascii_lowercase()))
    };
    for word in ["close", "resolve"] {
        if starts(word) {
            return Some(word.len() + usize::from(tail(word.len(), b"sd")));
        }
    }
    if starts("fix") {
        let long = bytes.get(3).is_some_and(|b| b.eq_ignore_ascii_case(&b'e')) && tail(4, b"sd");
        return Some(if long { 5 } else { 3 });
    }
    None
}

/// The issue number of a closing reference at the start of `text`, with the length of the match.
fn closing_at(text: &str) -> Option<(i64, usize)> {
    let mut at = keyword_len(text)?;
    if text[at..].starts_with(':') {
        at += 1;
    }
    let spaces = text[at..].len() - text[at..].trim_start().len();
    if spaces == 0 {
        return None;
    }
    at += spaces;
    let digits = text[at..].strip_prefix('#')?;
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 || digits.as_bytes().get(count).copied().is_some_and(is_word) {
        return None;
    }
    let number = digits[..count].parse().ok()?;
    Some((number, at + 1 + count))
}

/// Issue numbers of the same repository that a pull request description closes, ascending and unique.
/// GitHub and GitLab understand the same keywords; `owner/repo#N` and urls do not count.
#[must_use]
pub fn closing_issues(description: &str) -> Vec<i64> {
    let bytes = description.as_bytes();
    let mut found = BTreeSet::new();
    let mut at = 0;
    while at < bytes.len() {
        let boundary = at == 0 || !(is_word(bytes[at - 1]) || b"/#-".contains(&bytes[at - 1]));
        let hit = description
            .get(at..)
            .filter(|_| boundary)
            .and_then(closing_at);
        if let Some((number, len)) = hit {
            found.insert(number);
            at += len;
        } else {
            at += 1;
        }
    }
    found.into_iter().collect()
}

/// Parent, blockers and links a forge without native relations keeps in a block at the end of the body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relations {
    pub parent: Option<String>,
    pub blocked_by: Vec<String>,
    pub links: Vec<String>,
}

/// Splits a stored body into the user-visible body and the relations block.
#[must_use]
pub fn parse_relations(stored: &str) -> (String, Relations) {
    let none = || (stored.to_owned(), Relations::default());
    let trimmed = stored.trim_end();
    let Some(end) = trimmed.strip_suffix(RELATIONS_END).map(str::len) else {
        return none();
    };
    let Some(start) = stored.find(RELATIONS_START) else {
        return none();
    };
    let content_start = start + RELATIONS_START.len();
    if content_start > end {
        return none();
    }
    let mut relations = Relations::default();
    for line in stored[content_start..end].split('\n') {
        let line = line.trim_start();
        for label in ["Parent", "Blocked by", "Link"] {
            let Some(value) = line
                .strip_prefix(label)
                .and_then(|l| l.strip_prefix(':'))
                .map(str::trim)
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            let bare = value.strip_prefix('#').unwrap_or(value);
            match label {
                "Parent" => relations.parent = Some(bare.to_owned()),
                "Blocked by" => relations.blocked_by.push(bare.to_owned()),
                _ => relations.links.push(value.to_owned()),
            }
        }
    }
    let body_end = stored[..start].trim_end_matches('\n').len();
    (stored[..body_end].to_owned(), relations)
}

/// Appends the relations block to `body`, replacing an existing one; no block when there are no relations.
#[must_use]
pub fn render_relations(body: &str, relations: &Relations) -> String {
    let lines: Vec<String> = relations
        .parent
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| format!("Parent: #{p}"))
        .chain(
            relations
                .blocked_by
                .iter()
                .map(|b| format!("Blocked by: #{b}")),
        )
        .chain(relations.links.iter().map(|u| format!("Link: {u}")))
        .collect();
    let (clean, _) = parse_relations(body);
    if lines.is_empty() {
        return clean;
    }
    format!(
        "{clean}\n\n{RELATIONS_START}\n{}\n{RELATIONS_END}",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_references() {
        let cases: &[(&str, &[i64])] = &[
            ("Closes #12", &[12]),
            ("fixes #3, Resolved #1 and close #2", &[1, 2, 3]),
            ("FIXED: #7", &[7]),
            ("fix #4\nfix #4", &[4]),
            ("closes owner/repo#5", &[]),
            ("closes https://x/y/issues/5", &[]),
            ("prefix-closes #5", &[]),
            ("unfixes #5", &[]),
            ("closes #5a", &[]),
            ("closes #", &[]),
            ("closes#5", &[]),
            ("closes\n#5", &[5]),
            ("closes #5\nresolves #9", &[5, 9]),
            ("fixe #5", &[]),
            ("see closes", &[]),
            ("(closes #8)", &[8]),
            ("é closes #2", &[2]),
        ];
        for (text, want) in cases {
            assert_eq!(closing_issues(text), *want, "{text:?}");
        }
    }

    fn rel(parent: Option<&str>, blocked: &[&str], links: &[&str]) -> Relations {
        Relations {
            parent: parent.map(str::to_owned),
            blocked_by: blocked.iter().map(|s| (*s).to_owned()).collect(),
            links: links.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn relations_round_trip() {
        let r = rel(Some("1"), &["2", "3"], &["https://x/y"]);
        let stored = render_relations("text", &r);
        let block = "<!-- bauherr:relations -->\nParent: #1\nBlocked by: #2\nBlocked by: #3\nLink: https://x/y\n";
        assert_eq!(
            stored,
            format!("text\n\n{block}<!-- /bauherr:relations -->")
        );
        assert_eq!(parse_relations(&stored), ("text".to_owned(), r));
    }

    #[test]
    fn rendering_replaces_or_removes_the_block() {
        let once = render_relations("t", &rel(Some("1"), &[], &[]));
        let twice = render_relations(&once, &rel(Some("2"), &[], &[]));
        assert_eq!(twice.matches("<!-- bauherr:relations -->").count(), 1);
        assert!(twice.contains("Parent: #2"));
        assert_eq!(render_relations(&once, &Relations::default()), "t");
    }

    #[test]
    fn parsing_a_body_without_a_block_or_with_a_misplaced_one() {
        let plain = ("plain".to_owned(), Relations::default());
        assert_eq!(parse_relations("plain"), plain);
        let middle = "a\n<!-- bauherr:relations -->\nParent: #1\n<!-- /bauherr:relations -->\nmore";
        assert_eq!(
            parse_relations(middle),
            (middle.to_owned(), Relations::default())
        );
    }

    #[test]
    fn parsing_ignores_unknown_lines_and_trailing_whitespace() {
        let stored = "b\n\n\n<!-- bauherr:relations -->\n  Parent:   #9  \nnoise\nLink: #keep\nBlocked by:\n<!-- /bauherr:relations -->\n\n";
        assert_eq!(
            parse_relations(stored),
            ("b".to_owned(), rel(Some("9"), &[], &["#keep"]))
        );
    }
}
