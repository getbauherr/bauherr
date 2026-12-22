use super::release::release_checks;
use super::{BranchProtection, Executor, Pull};
use super::{
    Change, CheckId, Finding, Fix, RECENT_PULLS, ReadinessFacts, RiskSuggestion, SESSION_ROLES,
    Status, finding, ticket_fix,
};
use crate::limits::is_js_space;

const SETTINGS_RISK: &str = "#gates";
const NO_PULLS: &str = "No pull request is mirrored yet.";
const NOT_READ: &str = "The repository facts are not read yet.";

fn gap(id: CheckId, title: &str, detail: impl Into<String>, fix: Option<Fix>) -> Finding {
    finding(id, Status::Gap, title, detail, fix)
}

fn ready(id: CheckId, title: impl Into<String>) -> Finding {
    finding(id, Status::Ready, title, "", None)
}

fn unknown(id: CheckId, title: &str, detail: &str) -> Finding {
    finding(id, Status::Unknown, title, detail, None)
}

fn seen_on(pulls: &[Pull]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for name in pulls.iter().flat_map(|pull| &pull.checks) {
        if !seen.contains(name) {
            seen.push(name.clone());
        }
    }
    seen.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    seen
}

fn requiring(seen: &[String]) -> Option<Fix> {
    (!seen.is_empty()).then(|| Fix::Setting {
        label: format!("Require these {}", seen.len()),
        change: Change::RequiredChecks {
            names: seen.to_vec(),
        },
    })
}

pub fn required_checks(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::RequiredChecks;
    let seen = seen_on(&facts.pulls);
    if facts.required_checks.is_empty() {
        let ran = if seen.is_empty() {
            String::new()
        } else {
            format!(
                " The repository runs {} on pull requests: {}.",
                seen.len(),
                seen.join(", ")
            )
        };
        let detail =
            format!("The factory merges as soon as Verify passes, without waiting for CI.{ran}");
        return gap(id, "No required checks", detail, requiring(&seen));
    }
    if facts.pulls.is_empty() {
        return unknown(id, "Required checks not compared yet", NO_PULLS);
    }
    let missing: Vec<&str> = facts
        .required_checks
        .iter()
        .filter(|name| !seen.contains(name))
        .map(String::as_str)
        .collect();
    if missing.is_empty() {
        return ready(
            id,
            format!("required checks that ran ({})", facts.required_checks.len()),
        );
    }
    let detail = format!(
        "It ran on none of the last {RECENT_PULLS} pull requests, so Verify may wait for it forever."
    );
    gap(
        id,
        &format!("Required check {} has not run", missing.join(", ")),
        detail,
        requiring(&seen),
    )
}

pub fn ci_runs(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::CiRuns;
    if facts.pulls.is_empty() {
        return unknown(id, "CI not compared yet", NO_PULLS);
    }
    if !seen_on(&facts.pulls).is_empty() {
        return ready(id, "CI runs on pull requests");
    }
    let detail = format!(
        "No check ran on any of the last {} pull requests.",
        facts.pulls.len()
    );
    let fix = ticket_fix(
        "Run CI on pull requests",
        "Add a workflow that builds the project and runs its tests and lint on every pull request.",
    );
    gap(id, "No CI on pull requests", detail, Some(fix))
}

fn suggestion_text(sets: &[RiskSuggestion]) -> String {
    sets.iter()
        .map(|set| format!("{} ({})", set.name, set.paths.join(", ")))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn risk_areas(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::RiskAreas;
    if !facts.risk_areas.is_empty() {
        return ready(id, format!("risk areas ({})", facts.risk_areas.len()));
    }
    let sets = facts
        .repository
        .as_ref()
        .and_then(|repository| repository.risk_suggestions.clone())
        .unwrap_or_default();
    let detail = "Every Brief without another reason is approved by the rule.";
    if sets.is_empty() {
        let fix = Fix::Link {
            label: "Set risk areas".to_owned(),
            href: SETTINGS_RISK.to_owned(),
        };
        return gap(id, "No risk areas", detail, Some(fix));
    }
    let detail = format!(
        "{detail} Suggested from the repository: {}.",
        suggestion_text(&sets)
    );
    let fix = Fix::Setting {
        label: "Review areas".to_owned(),
        change: Change::RiskAreas { sets },
    };
    gap(id, "No risk areas", detail, Some(fix))
}

fn mentions_test(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|window| window.eq_ignore_ascii_case(b"test"))
}

/// Whether AGENTS.md names a test command: a code span or a line inside a code block that says `test`.
pub fn names_test_command(text: &str) -> bool {
    let mut fenced = false;
    for line in text.split('\n') {
        if line.trim_start_matches(is_js_space).starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let spans = line.split('`').collect::<Vec<_>>();
        let in_span = spans.len() > 2 && spans[1..spans.len() - 1].iter().any(|s| mentions_test(s));
        if in_span || (fenced && mentions_test(line)) {
            return true;
        }
    }
    false
}

pub fn agents_file(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::AgentsFile;
    let Some(repository) = &facts.repository else {
        return unknown(id, "AGENTS.md not read yet", NOT_READ);
    };
    let fix = || {
        ticket_fix(
            "Add an AGENTS.md with the build and test commands",
            "Write an AGENTS.md at the repository root: what the project is, the commands to install, build, lint \
             and test it, and where things live. Keep it short: only what the code cannot say.",
        )
    };
    if !repository.has_agents_file {
        let detail = "Agents learn the build and test commands from scratch on every run.";
        return gap(id, "No AGENTS.md", detail, Some(fix()));
    }
    if repository
        .agents_file
        .as_deref()
        .is_some_and(|text| !names_test_command(text))
    {
        let detail = "Agents have to find out how to run the tests on every run.";
        return gap(id, "AGENTS.md names no test command", detail, Some(fix()));
    }
    ready(id, "AGENTS.md with a test command")
}

pub fn issue_forms(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::IssueForms;
    let Some(repository) = &facts.repository else {
        return unknown(id, "Issue forms not read yet", NOT_READ);
    };
    if repository.issue_form_count > 0 {
        return ready(id, format!("issue forms ({})", repository.issue_form_count));
    }
    let fix = ticket_fix(
        "Add issue forms for bugs and changes",
        "Add issue forms for a bug report and a change request that ask for the facts an agent needs.",
    );
    gap(
        id,
        "No issue forms",
        "Reporters write issues without the facts an agent needs.",
        Some(fix),
    )
}

/// Only for a Product whose agents are sessions; `None` for a Runner Product.
pub fn sessions(facts: &ReadinessFacts) -> Option<Finding> {
    let id = CheckId::Sessions;
    if facts.executor != Executor::Session {
        return None;
    }
    let missing: Vec<&str> = SESSION_ROLES
        .into_iter()
        .filter(|role| !facts.roles_seen.iter().any(|seen| seen == role))
        .collect();
    if missing.is_empty() {
        return Some(ready(
            id,
            "a builder, reviewer and verifier session seen today",
        ));
    }
    let fix = Fix::Link {
        label: "Connect a session".to_owned(),
        href: "/settings/api-key".to_owned(),
    };
    Some(gap(
        id,
        &format!("No {} session seen today", missing.join(", ")),
        "Runs of that role wait until one connects.",
        Some(fix),
    ))
}

pub fn branch_protection(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::BranchProtection;
    let state = facts
        .repository
        .as_ref()
        .map_or(BranchProtection::Unknown, |repository| {
            repository.branch_protected
        });
    match state {
        BranchProtection::Yes => ready(id, "branch protection on"),
        BranchProtection::No => finding(
            id,
            Status::Note,
            "Branch protection is off",
            "Shown for information: the factory does not change it.",
            None,
        ),
        BranchProtection::Unknown => unknown(
            id,
            "Branch protection unknown",
            "The forge does not tell this plan. Nothing to do unless you know it is off.",
        ),
    }
}

fn waited(minutes: i64) -> String {
    if minutes < 120 {
        format!("{minutes} min")
    } else {
        format!("{} h", minutes.div_euclid(60))
    }
}

pub fn checks_not_started(facts: &ReadinessFacts) -> Finding {
    let id = CheckId::ChecksNotStarted;
    let Some(first) = facts.waiting.first() else {
        return ready(id, "no ticket waits for checks that have not started");
    };
    let count = facts.waiting.len();
    let who = if count == 1 {
        "A ticket has".to_owned()
    } else {
        format!("{count} tickets have")
    };
    let detail = format!(
        "{who} waited up to {} for checks that have not started.",
        waited(first.waited_minutes)
    );
    let fix = Fix::Link {
        label: "Why".to_owned(),
        href: format!("/tickets/{}", first.record_id),
    };
    gap(id, "Checks have not started", detail, Some(fix))
}

/// Every check in the order of the screen; a check that does not apply is left out.
pub fn evaluate(facts: &ReadinessFacts) -> Vec<Finding> {
    let mut findings = vec![
        required_checks(facts),
        ci_runs(facts),
        risk_areas(facts),
        agents_file(facts),
        issue_forms(facts),
    ];
    findings.extend(sessions(facts));
    findings.push(branch_protection(facts));
    findings.push(checks_not_started(facts));
    findings.extend(release_checks(facts));
    findings
}

pub fn describe_change(change: &Change) -> String {
    match change {
        Change::RequiredChecks { names } => names.join(", "),
        Change::RiskAreas { sets } => sets
            .iter()
            .map(|set| format!("{}: {}", set.name, set.paths.join(", ")))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}
