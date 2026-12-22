//! The range of a Retro as the start form names it, and the range resolved against the forge.

use bauherr_core::insights::range::{Range, RangeInput, TagDate, resolve_range};
use chrono::{DateTime, Datelike, Days, NaiveDate, TimeDelta, Utc};

use super::Result;
use super::history::product_source;
use crate::forge_io::writer::WriteError;
use crate::state::AppState;

const FALLBACK_DAYS: i64 = 30;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec",
];

/// What the start form holds, every field as the text the owner left in it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RangeParams<'a> {
    pub range: &'a str,
    pub tag: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub since: &'a str,
}

/// A range to open a Retro on and the label it is known by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeChoice {
    pub input: RangeInput,
    pub label: String,
}

/// `2026-02-30` is read as 2 March, as the JavaScript `Date` the form was written for reads it.
fn day(text: &str) -> Option<DateTime<Utc>> {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(at, byte)| matches!(at, 4 | 7) || byte.is_ascii_digit());
    if !shaped {
        return None;
    }
    let (year, month, date): (i32, u32, u64) = (
        text[..4].parse().ok()?,
        text[5..7].parse().ok()?,
        text[8..].parse().ok()?,
    );
    if !(1..=31).contains(&date) {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, 1)?
        .checked_add_days(Days::new(date - 1))?
        .and_hms_opt(0, 0, 0)
        .map(|at| at.and_utc())
}

/// `5 Sept`: the day and the short month of an instant in UTC.
pub fn short_date(at: DateTime<Utc>) -> String {
    let month = MONTHS.get(at.month0() as usize).copied().unwrap_or("");
    format!("{} {month}", at.day())
}

/// The range the form asks for: a tag, two dates, or else since a date (30 days back when none).
/// `None` for dates that are missing or do not run forward.
pub fn range_from_params(params: &RangeParams<'_>, now: DateTime<Utc>) -> Option<RangeChoice> {
    if params.range == "tag" && !params.tag.is_empty() {
        return Some(RangeChoice {
            input: RangeInput::Tag(params.tag.to_owned()),
            label: format!("Since {}", params.tag),
        });
    }
    if params.range == "dates" {
        let (from, to) = (day(params.from)?, day(params.to)?);
        if from >= to {
            return None;
        }
        return Some(RangeChoice {
            input: RangeInput::Dates { from, to },
            label: format!("{} to {}", short_date(from), short_date(to)),
        });
    }
    let since = day(params.since);
    Some(RangeChoice {
        input: RangeInput::Since(since.unwrap_or_else(|| now - TimeDelta::days(FALLBACK_DAYS))),
        label: if params.since.is_empty() {
            format!("Last {FALLBACK_DAYS} days (no earlier Retro)")
        } else {
            "Since the last Retro".to_owned()
        },
    })
}

/// The range asked for. A tag or the last release is looked up on the Product's repository.
pub async fn range_of(
    state: &AppState,
    workspace: i64,
    product: i64,
    input: &RangeInput,
    now: DateTime<Utc>,
) -> Result<Range> {
    if !matches!(input, RangeInput::Tag(_) | RangeInput::LastRelease) {
        return Ok(resolve_range(input, now, None)?);
    }
    let (repo, connection) = product_source(&state.pool, workspace, product)
        .await?
        .ok_or_else(|| {
            WriteError::TargetNotFound(format!(
                "Product {product} has no repository in this Workspace: connect one first."
            ))
        })?;
    let forge = state
        .forges
        .forge(connection)
        .await
        .map_err(WriteError::from)?;
    let tags = if matches!(input, RangeInput::LastRelease) {
        forge.list_tags(&repo).await?
    } else {
        Vec::new()
    };
    let tagged = match input.tag(&tags)? {
        Some(tag) => {
            let created_at = forge
                .release_by_tag(&repo, &tag)
                .await?
                .and_then(|release| release.created_at);
            Some(TagDate { tag, created_at })
        }
        None => None,
    };
    Ok(resolve_range(input, now, tagged.as_ref())?)
}
