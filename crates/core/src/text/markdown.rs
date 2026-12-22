//! Text from outside made inert before it goes into a forge comment or issue.

use crate::limits::{is_js_space, js_trim};

const ZERO_WIDTH: char = '\u{200b}';
const SYNTAX: &str = "\\`*_{}[]()<>#!|~&";
const KEYWORDS: [(&str, &[&str]); 3] = [
    ("clos", &["e", "es", "ed"]),
    ("fix", &["es", "ed", ""]),
    ("resolv", &["e", "es", "ed"]),
];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn collapsed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for c in text.chars() {
        if is_js_space(c) {
            in_space = true;
        } else {
            if in_space {
                out.push(' ');
                in_space = false;
            }
            out.push(c);
        }
    }
    if in_space {
        out.push(' ');
    }
    js_trim(&out).to_owned()
}

fn break_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '@' && chars.peek() != Some(&ZERO_WIDTH) {
            out.push(ZERO_WIDTH);
        }
    }
    out
}

fn starts_with_ignoring_case(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let mut end = at;
    for expected in word.chars() {
        let found = chars.get(end)?;
        if !found.eq_ignore_ascii_case(&expected) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

fn names_a_link(chars: &[char], at: usize) -> bool {
    match chars.get(at) {
        Some('#') => chars.get(at + 1).is_some_and(char::is_ascii_digit),
        Some(_) => starts_with_ignoring_case(chars, at, "http").is_some_and(|end| {
            let secure = starts_with_ignoring_case(chars, end, "s").unwrap_or(end);
            chars.get(secure) == Some(&':') || chars.get(end) == Some(&':')
        }),
        None => false,
    }
}

fn link_follows(chars: &[char], end: usize) -> bool {
    let nonword = chars[end..].iter().take_while(|c| !is_word(**c)).count();
    if nonword == 0 {
        return false;
    }
    let start = end + nonword;
    let last = (start..chars.len())
        .find(|at| is_js_space(chars[*at]))
        .unwrap_or(chars.len());
    (end + 1..=last).any(|at| names_a_link(chars, at))
}

fn closing_keyword_end(chars: &[char], at: usize) -> Option<usize> {
    if at > 0 && is_word(chars[at - 1]) {
        return None;
    }
    KEYWORDS.iter().find_map(|(stem, endings)| {
        let stem_end = starts_with_ignoring_case(chars, at, stem)?;
        endings.iter().find_map(|ending| {
            let end = starts_with_ignoring_case(chars, stem_end, ending)?;
            (chars.get(end) != Some(&ZERO_WIDTH) && link_follows(chars, end)).then_some(end)
        })
    })
}

fn break_closing_keywords(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if let Some(end) = closing_keyword_end(&chars, at) {
            out.extend(&chars[at..end]);
            out.push(ZERO_WIDTH);
            at = end;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

/// One line of outside text that cannot mention anyone or close an issue: white space collapsed, a zero-width
/// space after every `@` and after a closing keyword that is followed by an issue number or a link.
pub fn inert(text: &str) -> String {
    break_closing_keywords(&break_mentions(&collapsed(text)))
}

fn escape_syntax(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        if SYNTAX.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn starts_a_list(line: &str) -> bool {
    let rest = line.trim_start_matches(is_js_space);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    matches!(rest.chars().next(), Some('-' | '+' | '='))
        || (digits > 0 && matches!(rest[digits..].chars().next(), Some('.' | ')')))
}

/// Several lines of outside text that render as plain text: each line made inert, markdown syntax escaped with a
/// backslash and a list marker at the start of a line escaped.
pub fn inert_block(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let escaped = escape_syntax(&inert(line.strip_suffix('\r').unwrap_or(line)));
            if starts_a_list(&escaped) {
                let indent = escaped.len() - escaped.trim_start_matches(is_js_space).len();
                format!("{}\\{}", &escaped[..indent], &escaped[indent..])
            } else {
                escaped
            }
        })
        .collect();
    lines.join("\n")
}
