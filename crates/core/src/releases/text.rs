//! Cleaning of ticket texts for release notes: no markup, links, addresses or references.

use crate::limits::is_js_space;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(c: char) -> bool {
    is_word(c) || c == '.' || c == '-'
}

/// `<...>` becomes a space.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push(' ');
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

/// Every run of non-space characters that holds `x@y.z` becomes a space.
fn without_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if is_address(token) {
            out.push(' ');
        } else {
            out.push_str(token);
        }
        token.clear();
    };
    for c in text.chars() {
        if is_js_space(c) {
            flush(&mut token, &mut out);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

fn is_address(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let Some(at) = chars.iter().skip(1).position(|c| *c == '@').map(|p| p + 1) else {
        return false;
    };
    chars
        .iter()
        .enumerate()
        .rev()
        .find(|(_, c)| **c == '.')
        .is_some_and(|(dot, _)| dot >= at + 2 && dot + 2 <= chars.len())
}

/// `https?://` and the non-space run after it become a space.
fn without_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let scheme = ["https://", "http://"]
            .iter()
            .find(|scheme| rest.starts_with(**scheme))
            .map(|scheme| scheme.len());
        let run = scheme.map(|len| rest[len..].find(is_js_space).unwrap_or(rest.len() - len));
        match (scheme, run) {
            (Some(len), Some(run)) if run > 0 => {
                out.push(' ');
                at += len + run;
            }
            _ => {
                let Some(c) = rest.chars().next() else { break };
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    out
}

/// The length of a reference at the start of `rest`: `owner/repo#12` or `#12`.
fn reference_len(rest: &str, before: Option<char>) -> Option<usize> {
    let digits = |from: usize| {
        let count = rest[from..].bytes().take_while(u8::is_ascii_digit).count();
        (count > 0).then_some(from + count)
    };
    let first = rest.chars().next()?;
    let boundary = is_word(first) != before.is_some_and(is_word);
    if boundary && is_name(first) {
        let owner = rest.find(|c| !is_name(c))?;
        if owner > 0 && rest[owner..].starts_with('/') {
            let repo = rest[owner + 1..]
                .find(|c| !is_name(c))
                .map(|p| p + owner + 1)?;
            if repo > owner + 1
                && rest[repo..].starts_with('#')
                && let Some(end) = digits(repo + 1)
            {
                return Some(end);
            }
        }
    }
    if rest.starts_with('#') {
        digits(1)
    } else {
        None
    }
}

fn without_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if let Some(len) = reference_len(rest, before) {
            out.push(' ');
            before = rest[..len].chars().last();
            at += len;
        } else if let Some(c) = rest.chars().next() {
            out.push(c);
            before = Some(c);
            at += c.len_utf8();
        }
    }
    out
}

/// The text as plain words: no tags, addresses, links, references or markdown marks.
pub fn clean(text: &str) -> String {
    let plain = without_references(&without_urls(&without_addresses(&without_tags(text))));
    let unmarked = plain.replace(['@', '`', '*', '_', '[', ']', '<', '>'], "");
    words(&unmarked)
        .join(" ")
        .trim_start_matches(|c: char| is_js_space(c) || matches!(c, '-' | '*' | '•'))
        .to_owned()
}

/// The words of a text, split at white space.
pub fn words(text: &str) -> Vec<&str> {
    text.split(is_js_space)
        .filter(|word| !word.is_empty())
        .collect()
}

/// The first `max` words, joined with single spaces.
pub fn first_words(text: &str, max: usize) -> String {
    words(text)
        .into_iter()
        .take(max)
        .collect::<Vec<_>>()
        .join(" ")
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The first sentence, at most `max` words, capitalised and ended by a full stop; empty if none.
pub fn sentence(text: &str, max: usize) -> String {
    let cleaned = clean(text);
    let first = cleaned
        .match_indices(is_js_space)
        .find(|(at, _)| cleaned[..*at].ends_with(['.', '!', '?']))
        .map_or(cleaned.as_str(), |(at, _)| &cleaned[..at]);
    let cut = first_words(first, max);
    let cut = cut.trim_end_matches(|c: char| matches!(c, ',' | ';' | ':') || is_js_space(c));
    if cut.is_empty() {
        return String::new();
    }
    let text = capitalised(cut);
    if text.ends_with(['.', '!', '?']) {
        text
    } else {
        format!("{text}.")
    }
}

/// A heading of at most `max` words, capitalised, without a closing mark.
pub fn title(text: &str, max: usize) -> String {
    let cleaned = clean(text);
    let trimmed = cleaned.trim_end_matches(['.', '!', '?', ':', ';', ',']);
    capitalised(&first_words(trimmed, max))
}
