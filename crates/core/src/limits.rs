pub mod read;

pub const NOTE_MAX: usize = 1000;

pub const FILE_MAX_BYTES: usize = 10 * 1024 * 1024;
pub const MESSAGE_FILES_MAX: usize = 10;
pub const MESSAGE_TEXT_MAX: usize = 10_000;
pub const TEXT_FILE_TYPES: [&str; 3] = ["text/plain", "text/markdown", "text/csv"];
pub const FILE_TYPES: [&str; 7] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "application/pdf",
    "text/plain",
    "text/markdown",
    "text/csv",
];

pub const IMAGE_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const HTML_MAX_BYTES: usize = 1024 * 1024;
pub const RUN_IMAGE_MAX: usize = 12;
pub const RECORD_IMAGE_MAX: usize = 30;
pub const UPLOAD_TTL_MS: i64 = 10 * 60_000;

/// White space as JavaScript's `trim` and `\s` see it: no U+0085, but U+FEFF.
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// Length as the stored schemas count it: Unicode code points.
pub fn text_len(text: &str) -> usize {
    text.chars().count()
}

/// Length as JavaScript's `String.length` counts it: UTF-16 units.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The first `units` UTF-16 units like JavaScript's `slice(0, units)`, never half of a pair.
pub fn utf16_prefix(text: &str, units: usize) -> &str {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        used += c.len_utf16();
        if used > units {
            return &text[..at];
        }
    }
    text
}

/// Writes a number the way JavaScript's JSON does: a whole number without a fraction.
#[allow(clippy::trivially_copy_pass_by_ref, clippy::cast_possible_truncation)]
pub fn js_number<S: serde::Serializer>(number: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        serializer.serialize_i64(*number as i64)
    } else {
        serializer.serialize_f64(*number)
    }
}
