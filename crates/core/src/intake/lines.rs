use crate::limits::is_js_space;

const fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn lazy_text(rest: &str) -> Option<&str> {
    for (at, c) in rest.char_indices() {
        if is_line_end(c) {
            return None;
        }
        let end = at + c.len_utf8();
        if rest[end..]
            .trim_start_matches(is_js_space)
            .trim_start_matches('#')
            .is_empty()
        {
            return Some(&rest[..end]);
        }
    }
    None
}

/// The text of a `#` heading line (`^#{1,6}\s*(.+?)\s*#*$`).
pub fn heading(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    (1..=hashes.min(6))
        .rev()
        .find_map(|k| lazy_text(line[k..].trim_start_matches(is_js_space)))
}

fn value_after(gap: &str) -> Option<&str> {
    let after = gap
        .trim_start_matches('*')
        .trim_start_matches(is_js_space)
        .strip_prefix(':')?;
    let value = after
        .trim_start_matches(is_js_space)
        .trim_start_matches('*')
        .trim_start_matches(is_js_space);
    (!value.chars().any(is_line_end)).then_some(value)
}

fn name_and_value(text: &str) -> Option<(&str, &str)> {
    for (count, (at, c)) in text.char_indices().enumerate() {
        if matches!(c, ':' | '*' | '\n') || count >= 40 {
            return None;
        }
        let end = at + c.len_utf8();
        let gap = &text[end..];
        let colon = gap
            .trim_start_matches('*')
            .trim_start_matches(is_js_space)
            .starts_with(':');
        if count >= 1 && colon {
            return value_after(gap).map(|value| (&text[..end], value));
        }
    }
    None
}

/// The name and value of a `Label: value` line (`^(?:[-*]\s*)?\**([^:*\n]{2,40}?)\**\s*:\s*\**\s*(.*)$`).
pub fn label(line: &str) -> Option<(&str, &str)> {
    let mut starts = Vec::new();
    if line.starts_with(['-', '*']) {
        let spaced = line[1..].trim_start_matches(is_js_space);
        let lead = line.len() - 1 - spaced.len();
        starts.push(line.len() - spaced.trim_start_matches('*').len());
        starts.extend(line[1..=lead].char_indices().rev().map(|(at, _)| 1 + at));
    }
    starts.push(line.len() - line.trim_start_matches('*').len());
    starts
        .into_iter()
        .find_map(|start| name_and_value(&line[start..]))
}
