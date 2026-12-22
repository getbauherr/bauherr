//! The fields most tools share, read with the rules and sentences of the zod schemas.

#![allow(clippy::option_option)]

use bauherr_core::limits::read::{Bound, Fields, Issue, Reader, Text};
use serde_json::Value;

/// A text that is trimmed and has no other rule.
pub(super) const TRIMMED: Text = Text {
    trim: true,
    min: 0,
    max: None,
};

const LEASE_TOKEN: Text = Text::FILLED.max(200);

/// The run a tool works on and the token that proves its claim.
pub(super) struct Lease {
    pub run_id: i64,
    pub token: String,
}

pub(super) fn positive(r: &mut Reader, d: &Fields, key: &str) -> Option<i64> {
    r.field(d, key, |r, v| r.int(v, &[Bound::Above(0)]))
}

pub(super) fn lease(r: &mut Reader, d: &Fields) -> Option<Lease> {
    let run_id = positive(r, d, "runId");
    let token = r.field(d, "leaseToken", |r, v| r.text(v, LEASE_TOKEN));
    Some(Lease {
        run_id: run_id?,
        token: token?,
    })
}

pub(super) fn text(r: &mut Reader, d: &Fields, key: &str, rule: Text) -> Option<String> {
    r.field(d, key, |r, v| r.text(v, rule))
}

pub(super) fn optional_text(
    r: &mut Reader,
    d: &Fields,
    key: &str,
    rule: Text,
) -> Option<Option<String>> {
    r.field(d, key, |r, v| r.optional(v, |r, v| r.text(v, rule)))
}

/// Reads the arguments of a tool: a strict object with the keys `known`.
pub(super) fn read<T>(
    raw: &Value,
    known: &[&str],
    fields: impl FnOnce(&mut Reader, &Fields) -> Option<T>,
) -> Result<T, Vec<Issue>> {
    let mut r = Reader::new();
    let value = r.object(Some(raw)).and_then(|d| {
        let value = fields(&mut r, d);
        r.strict(d, known);
        value
    });
    r.finish(value)
}
