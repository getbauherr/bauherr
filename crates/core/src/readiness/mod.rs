//! The readiness checklist of a Product: what the factory needs from a repository, and what holds tickets up.

mod checks;
mod fix;
mod held_up;
mod path_sets;
mod release;
mod semver;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::limits::read::words;

pub use checks::{
    agents_file, branch_protection, checks_not_started, ci_runs, describe_change, evaluate,
    issue_forms, names_test_command, required_checks, risk_areas, sessions,
};
pub use fix::{
    ReadinessInvalid, SettingData, SettingTarget, check_id_of, proposed_change, setting_data,
};
pub use held_up::{HELD_UP_DAYS, Held, HeldUp, NOT_STARTED_AFTER_MS, Stay, held_up};
pub use path_sets::{PathSetError, PathSets, format_path_sets, parse_path_sets};
pub use release::{RELEASE_CHECK_IDS, release_blocked, release_checks};
pub use semver::{
    highest_version, is_release, is_version, releases_only, sort_versions, version_input_of,
};

words! {
    pub enum CheckId {
        RequiredChecks = "required-checks",
        CiRuns = "ci-runs",
        RiskAreas = "risk-areas",
        AgentsFile = "agents-file",
        IssueForms = "issue-forms",
        Sessions = "sessions",
        BranchProtection = "branch-protection",
        ChecksNotStarted = "checks-not-started",
        ReleaseStagingDeploy = "release-staging-deploy",
        ReleaseStagingAddress = "release-staging-address",
        ReleaseProductionDeploy = "release-production-deploy",
        ReleaseVersionInput = "release-version-input",
        ReleaseCommitEndpoint = "release-commit-endpoint",
        ReleaseLastVersion = "release-last-version",
        ReleaseRights = "release-rights",
    }
}

words! {
    pub enum Status {
        Ready = "ready",
        Gap = "gap",
        Unknown = "unknown",
        Note = "note",
    }
}

words! {
    pub enum BranchProtection {
        Yes = "yes",
        No = "no",
        Unknown = "unknown",
    }
}

words! {
    pub enum Executor {
        Session = "session",
        Runner = "runner",
    }
}

words! {
    pub enum ReleaseMode {
        Factory = "factory",
        Direct = "direct",
    }
}

/// How many of the latest pull requests the checks look at.
pub const RECENT_PULLS: usize = 10;
pub const SESSION_ROLES: [&str; 3] = ["builder", "reviewer", "verifier"];

/// A risk area the repository's directories suggest: a set name and its paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RiskSuggestion {
    pub name: String,
    pub paths: Vec<String>,
}

/// A setting a gap proposes to change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "FixChange")]
#[serde(tag = "setting", rename_all = "kebab-case")]
pub enum Change {
    RequiredChecks { names: Vec<String> },
    RiskAreas { sets: Vec<RiskSuggestion> },
}

/// What a person can do about a gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Fix {
    Setting {
        label: String,
        change: Change,
    },
    Ticket {
        label: String,
        title: String,
        ask: String,
    },
    Link {
        label: String,
        href: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ReadinessFinding")]
pub struct Finding {
    pub id: CheckId,
    pub status: Status,
    pub title: String,
    pub detail: String,
    pub fix: Option<Fix>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryFacts {
    pub branch_protected: BranchProtection,
    pub has_agents_file: bool,
    pub agents_file: Option<String>,
    pub issue_form_count: i64,
    pub risk_suggestions: Option<Vec<RiskSuggestion>>,
}

/// What the daily check read about the release setup, as stored in `ticket_sources.release_facts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFacts {
    pub staging_workflow: Option<String>,
    pub production_workflow: Option<String>,
    pub version_input: Option<String>,
    pub staging_address: Option<String>,
    pub commit_endpoint: Option<bool>,
    pub last_version: Option<String>,
    pub can_write: bool,
}

/// A mirrored pull request, by the names of the checks that ran on it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pull {
    pub checks: Vec<String>,
}

/// A ticket that waits for checks that have not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingTicket {
    pub record_id: i64,
    pub number: i64,
    pub waited_minutes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessFacts {
    pub required_checks: Vec<String>,
    pub risk_areas: Vec<String>,
    pub pulls: Vec<Pull>,
    pub repository: Option<RepositoryFacts>,
    pub executor: Executor,
    pub roles_seen: Vec<String>,
    pub waiting: Vec<WaitingTicket>,
    pub release_mode: ReleaseMode,
    pub release: Option<ReleaseFacts>,
}

pub(crate) fn finding(
    id: CheckId,
    status: Status,
    title: impl Into<String>,
    detail: impl Into<String>,
    fix: Option<Fix>,
) -> Finding {
    Finding {
        id,
        status,
        title: title.into(),
        detail: detail.into(),
        fix,
    }
}

pub(crate) fn ticket_fix(title: &str, ask: &str) -> Fix {
    Fix::Ticket {
        label: "Make it a ticket".to_owned(),
        title: title.to_owned(),
        ask: ask.to_owned(),
    }
}
