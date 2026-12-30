//! The fingerprint of a value: SHA-256 over the JSON text JavaScript writes for it with sorted keys.

use std::cmp::Ordering;
use std::fmt::Write;

use serde_json::{Number, Value};
use sha2::{Digest, Sha256};

fn index_of(key: &str) -> Option<u32> {
    let canonical =
        key == "0" || (!key.starts_with('0') && key.bytes().all(|byte| byte.is_ascii_digit()));
    key.parse()
        .ok()
        .filter(|index| canonical && *index != u32::MAX)
}

/// Keys that are array indexes come first by number, the rest by UTF-16 units, as a JavaScript object keeps them.
fn key_order(a: &str, b: &str) -> Ordering {
    match (index_of(a), index_of(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.encode_utf16().cmp(b.encode_utf16()),
    }
}

/// A float the way JavaScript's `Number.prototype.toString` writes it.
fn js_float(number: f64) -> String {
    if number == 0.0 {
        return "0".to_owned();
    }
    let shortest = format!("{:e}", number.abs());
    let (mantissa, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
    let digits = mantissa.replace('.', "");
    let (count, point) = (
        i64::try_from(digits.len()).unwrap_or(0),
        exponent.parse::<i64>().unwrap_or(0) + 1,
    );
    let zeros = |many: i64| "0".repeat(usize::try_from(many).unwrap_or(0));
    let sign = if number < 0.0 { "-" } else { "" };
    if count <= point && point <= 21 {
        return format!("{sign}{digits}{}", zeros(point - count));
    }
    if 0 < point && point <= 21 {
        let (whole, fraction) = digits.split_at(usize::try_from(point).unwrap_or(0));
        return format!("{sign}{whole}.{fraction}");
    }
    if -6 < point && point <= 0 {
        return format!("{sign}0.{}{digits}", zeros(-point));
    }
    let (first, rest) = digits.split_at(1);
    let fraction = if rest.is_empty() {
        String::new()
    } else {
        format!(".{rest}")
    };
    let direction = if point > 0 { "+" } else { "-" };
    format!("{sign}{first}{fraction}e{direction}{}", (point - 1).abs())
}

fn js_number(number: &Number) -> String {
    const SAFE: u64 = 1 << 53;
    match (number.as_i64(), number.as_u64(), number.as_f64()) {
        (Some(whole), _, _) if whole.unsigned_abs() < SAFE => whole.to_string(),
        (_, Some(whole), _) if whole < SAFE => whole.to_string(),
        (_, _, Some(float)) => js_float(float),
        _ => "null".to_owned(),
    }
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Number(number) => out.push_str(&js_number(number)),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort_by(|a, b| key_order(a, b));
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}:", Value::String(key.clone()));
                write_canonical(&fields[key], out);
            }
            out.push('}');
        }
        scalar => {
            let _ = write!(out, "{scalar}");
        }
    }
}

pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

pub fn fingerprint(value: &Value) -> String {
    let digest = Sha256::digest(canonical_json(value).as_bytes());
    digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}
