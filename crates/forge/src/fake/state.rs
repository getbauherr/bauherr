use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, TimeZone, Utc};

use super::FakeOptions;
use super::record::{Call, Failure, Op};
use crate::types::{
    Budget, Check, Comment, DeployStart, Deployment, ForgeError, IssueState, PullRequest, Release,
};

pub(super) fn not_found(message: impl Into<String>) -> ForgeError {
    ForgeError::NotFound {
        message: message.into(),
    }
}

pub(super) fn rejected(message: impl Into<String>, status: u16) -> ForgeError {
    ForgeError::Rejected {
        message: message.into(),
        status,
    }
}

/// The counting clock and the shared sequence behind shas, comment ids and release ids.
#[derive(Debug, Default)]
pub(super) struct Counters {
    tick: i64,
    seq: u64,
    wall: bool,
}

impl Counters {
    pub fn now(&mut self) -> DateTime<Utc> {
        if self.wall {
            return Utc::now();
        }
        self.tick += 1;
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .unwrap_or_default()
            + Duration::seconds(self.tick)
    }

    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// Files of a branch in the order they were first written.
#[derive(Debug, Clone, Default)]
pub(super) struct Files(Vec<(String, String)>);

impl Files {
    pub fn get(&self, path: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, c)| c.as_str())
    }

    pub fn set(&mut self, path: &str, content: &str) {
        match self.0.iter_mut().find(|(p, _)| p == path) {
            Some((_, c)) => content.clone_into(c),
            None => self.0.push((path.to_owned(), content.to_owned())),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(p, c)| (p.as_str(), c.as_str()))
    }
}

#[derive(Debug, Clone)]
pub(super) struct BranchData {
    pub sha: String,
    pub files: Files,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Rel {
    pub parent: Option<i64>,
    pub blocked_by: Vec<i64>,
}

#[derive(Debug, Clone)]
pub(super) struct Ticket {
    pub number: i64,
    pub title: String,
    pub body: String,
    pub state: IssueState,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub author: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub close_reason: Option<crate::types::CloseReason>,
    pub rel: Rel,
    pub comments: Vec<Comment>,
}

#[derive(Debug)]
pub(super) struct Repo {
    pub name: String,
    pub default_branch: String,
    pub branches: BTreeMap<String, BranchData>,
    pub snapshots: HashMap<String, Files>,
    pub prs: Vec<PullRequest>,
    pub pr_comments: HashMap<i64, Vec<Comment>>,
    pub checks: HashMap<String, Vec<Check>>,
    pub commit_dates: HashMap<String, DateTime<Utc>>,
    pub releases: Vec<Release>,
    pub tags: Vec<String>,
    pub tag_shas: HashMap<String, String>,
    pub required_checks: Vec<String>,
    pub branch_protected: Option<bool>,
    pub deployments: HashMap<String, Deployment>,
    pub deploy_starts: Vec<DeployStart>,
    pub commit_endpoint: bool,
    pub can_write: bool,
    pub issued: i64,
    pub tickets: BTreeMap<i64, Ticket>,
    pub hidden: HashSet<i64>,
}

impl Repo {
    fn new(name: &str, counters: &mut Counters) -> Self {
        let sha = format!("sha{}", counters.next_seq());
        let mut snapshots = HashMap::new();
        snapshots.insert(sha.clone(), Files::default());
        Self {
            name: name.to_owned(),
            default_branch: "main".to_owned(),
            branches: BTreeMap::from([(
                "main".to_owned(),
                BranchData {
                    sha,
                    files: Files::default(),
                },
            )]),
            snapshots,
            prs: Vec::new(),
            pr_comments: HashMap::new(),
            checks: HashMap::new(),
            commit_dates: HashMap::new(),
            releases: Vec::new(),
            tags: Vec::new(),
            tag_shas: HashMap::new(),
            required_checks: Vec::new(),
            branch_protected: Some(false),
            deployments: HashMap::new(),
            deploy_starts: Vec::new(),
            commit_endpoint: false,
            can_write: true,
            issued: 0,
            tickets: BTreeMap::new(),
            hidden: HashSet::new(),
        }
    }

    pub fn sha_of(&self, branch: &str) -> String {
        self.branches
            .get(branch)
            .map(|b| b.sha.clone())
            .unwrap_or_default()
    }

    pub fn pr_mut(&mut self, number: i64) -> Result<&mut PullRequest, ForgeError> {
        self.prs
            .iter_mut()
            .find(|p| p.number == number)
            .ok_or_else(|| not_found(format!("no PR {number}")))
    }
}

#[derive(Debug)]
pub(super) struct State {
    pub options: FakeOptions,
    pub counters: Counters,
    pub acting_as: String,
    pub budget: Option<Budget>,
    pub repos: Vec<Repo>,
    pub failures: Vec<Failure>,
    pub calls: Vec<Call>,
}

impl State {
    pub fn new(options: FakeOptions) -> Self {
        Self {
            counters: Counters {
                wall: options.wall_clock,
                ..Counters::default()
            },
            options,
            acting_as: "factory".to_owned(),
            budget: None,
            repos: Vec::new(),
            failures: Vec::new(),
            calls: Vec::new(),
        }
    }

    /// The repository, created on first use, with the clock and the options borrowed beside it.
    pub fn split(&mut self, name: &str) -> (&mut Repo, &mut Counters, &FakeOptions) {
        let at = self
            .repos
            .iter()
            .position(|r| r.name == name)
            .unwrap_or_else(|| {
                self.repos.push(Repo::new(name, &mut self.counters));
                self.repos.len() - 1
            });
        (&mut self.repos[at], &mut self.counters, &self.options)
    }

    pub fn repo(&mut self, name: &str) -> &mut Repo {
        self.split(name).0
    }
}

impl State {
    /// The failure that applies to this call, spent by one use when it counts them.
    pub fn take_failure(&mut self, op: Op, repo: &str, key: Option<&str>) -> Option<Failure> {
        let at = self.failures.iter().position(|f| {
            f.op == op
                && f.repo.as_deref().is_none_or(|r| r == repo)
                && f.number
                    .is_none_or(|n| key.is_some_and(|k| k == n.to_string()))
        })?;
        let failure = self.failures[at].clone();
        if let Some(times) = failure.times {
            if times <= 1 {
                self.failures.remove(at);
            } else {
                self.failures[at].times = Some(times - 1);
            }
        }
        Some(failure)
    }
}
