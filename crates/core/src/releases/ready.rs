//! The pure rules of "is this product ready to release": breaking changes, which tags count and
//! why a release is refused.

use std::collections::HashSet;

use serde_json::Value;

use super::run_steps::TicketRef;
use super::version::ChangeFacts;

/// A pull request title like `feat(scope)!: ...`, or a label `breaking`, marks a breaking change.
pub fn is_breaking(title: Option<&str>, labels: &[String]) -> bool {
    let conventional = |title: &str| {
        let rest = title.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        if rest.len() == title.len() {
            return false;
        }
        let rest = match rest.strip_prefix('(') {
            Some(scope) => scope.split_once(')').map(|(_, rest)| rest),
            None => Some(rest),
        };
        rest.is_some_and(|rest| rest.starts_with("!:"))
    };
    title.is_some_and(conventional)
        || labels
            .iter()
            .any(|label| label.to_lowercase() == "breaking")
}

/// Whether the record's result lists a change tagged `visible`.
pub fn is_visible(data: &Value) -> bool {
    tags_of(data).is_some_and(|tags| tags.iter().any(|tag| tag == "visible"))
}

fn tags_of(data: &Value) -> Option<Vec<String>> {
    let fields = data.as_object()?;
    match fields.get("result") {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Object(result)) => result
            .get("changes")?
            .as_array()?
            .iter()
            .map(|change| Some(change.as_object()?.get("tag")?.as_str()?.to_owned()))
            .collect(),
        Some(_) => None,
    }
}

/// What a merged ticket's record says about the version; data that does not read says nothing.
pub fn change_facts(data: Option<&Value>, breaking: bool) -> ChangeFacts {
    let read = data.and_then(|data| {
        let kind = match data.as_object()?.get("type") {
            None => None,
            Some(Value::String(kind)) => Some(kind.as_str()),
            Some(_) => return None,
        };
        Some((kind == Some("bug"), tags_of(data)?))
    });
    let (bug, tags) = read.unwrap_or_default();
    ChangeFacts {
        bug,
        tags,
        breaking,
    }
}

/// A finished run of the product: its version and the tickets it released.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneRun {
    pub version: String,
    pub tickets: Vec<TicketRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tags {
    /// The tags the next version is proposed from.
    pub proposal: Vec<String>,
    /// Every tag the owner may not choose again.
    pub taken: Vec<String>,
    /// The records of the runs the forge does not list yet: they count as released at once.
    pub released: HashSet<i64>,
}

fn unique(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = Vec::new();
    for name in names {
        if !seen.contains(&name) {
            seen.push(name);
        }
    }
    seen
}

/// The tags of a product: those of the forge without the versions of unfinished runs, plus the
/// versions of finished runs the forge does not list yet.
pub fn tags_of_product(
    forge_tags: &[String],
    unfinished: &[String],
    done: &[DoneRun],
    used: &[String],
) -> Tags {
    let finished: Vec<&DoneRun> = done
        .iter()
        .filter(|run| !forge_tags.contains(&run.version))
        .collect();
    let proposal: Vec<String> = forge_tags
        .iter()
        .filter(|tag| !unfinished.contains(tag))
        .cloned()
        .chain(finished.iter().map(|run| run.version.clone()))
        .collect();
    Tags {
        taken: unique(
            proposal
                .iter()
                .cloned()
                .chain(forge_tags.iter().cloned())
                .chain(used.iter().cloned()),
        ),
        proposal,
        released: finished
            .iter()
            .flat_map(|run| run.tickets.iter().map(|ticket| ticket.record_id))
            .collect(),
    }
}

/// How the repository's release setup reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseMode {
    pub direct: bool,
    pub blocked: bool,
}

/// Why nothing can be released now, the first reason that applies. `product` is `None` when the
/// product is not found; `sha` is the build staging reports.
pub fn refusal_of(
    open_run: Option<&str>,
    product: Option<ReleaseMode>,
    ticket_count: usize,
    sha: Option<&str>,
) -> Option<String> {
    if let Some(version) = open_run {
        return Some(format!("Releasing {version} is not finished yet."));
    }
    let Some(mode) = product else {
        return Some("This product is not found.".to_owned());
    };
    if mode.direct {
        return Some("This product releases without the factory.".to_owned());
    }
    if mode.blocked {
        return Some(
            "The repository has release gaps. Fix them in the product settings first.".to_owned(),
        );
    }
    if ticket_count == 0 {
        return Some("Nothing was merged since the last version.".to_owned());
    }
    if sha.is_none() {
        return Some("Staging reports no deployment, so there is no build to release.".to_owned());
    }
    None
}
