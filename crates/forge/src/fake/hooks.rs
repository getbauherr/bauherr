use chrono::{DateTime, Utc};

use super::FakeForge;
use super::record::{Call, Failure};
use super::state::State;
use crate::types::{
    Branch, Budget, Check, Comment, DeployStart, Deployment, Issue, NewIssue, NewRelease,
    PullRequest, Release, Result,
};

/// Test and e2e seed controls. They are not forge calls: never recorded, never failed.
impl FakeForge {
    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.lock())
    }

    /// Author of comments and pull requests from now on.
    pub fn acting_as(&self, login: &str) {
        self.with(|s| login.clone_into(&mut s.acting_as));
    }

    pub fn create_branch(&self, repo: &str, name: &str, from: Option<&str>) -> Result<Branch> {
        self.with(|s| s.create_branch(repo, name, from))
    }

    /// Writes the file on a new commit of `branch` and returns its sha.
    pub fn commit(&self, repo: &str, branch: &str, path: &str, content: &str) -> Result<String> {
        self.with(|s| s.commit(repo, branch, path, content))
    }

    pub fn set_checks(&self, repo: &str, sha: &str, checks: Vec<Check>) {
        self.with(|s| {
            s.repo(repo).checks.insert(sha.to_owned(), checks);
        });
    }

    pub fn set_required_checks(&self, repo: &str, names: Vec<String>) {
        self.with(|s| s.repo(repo).required_checks = names);
    }

    pub fn set_branch_protected(&self, repo: &str, value: Option<bool>) {
        self.with(|s| s.repo(repo).branch_protected = value);
    }

    pub fn set_can_write(&self, repo: &str, value: bool) {
        self.with(|s| s.repo(repo).can_write = value);
    }

    pub fn set_commit_endpoint(&self, repo: &str, value: bool) {
        self.with(|s| s.repo(repo).commit_endpoint = value);
    }

    pub fn set_commit_date(&self, repo: &str, sha: &str, at: DateTime<Utc>) {
        self.with(|s| {
            s.repo(repo).commit_dates.insert(sha.to_owned(), at);
        });
    }

    /// `None` removes the deployment of `environment`.
    pub fn set_deployment(&self, repo: &str, environment: &str, deployment: Option<Deployment>) {
        self.with(|s| {
            let deployments = &mut s.repo(repo).deployments;
            match deployment {
                Some(d) => deployments.insert(environment.to_owned(), d),
                None => deployments.remove(environment),
            };
        });
    }

    #[must_use]
    pub fn deploy_starts(&self, repo: &str) -> Vec<DeployStart> {
        self.with(|s| s.repo(repo).deploy_starts.clone())
    }

    /// A published release; `created_at` defaults to now.
    pub fn add_release(
        &self,
        repo: &str,
        tag: &str,
        sha: &str,
        body: &str,
        created_at: Option<DateTime<Utc>>,
    ) -> Release {
        self.with(|s| {
            let new = NewRelease {
                tag: tag.to_owned(),
                sha: sha.to_owned(),
                name: tag.to_owned(),
                body: body.to_owned(),
            };
            s.add_release(repo, false, new, created_at)
        })
    }

    /// Every release in insertion order, drafts included.
    #[must_use]
    pub fn releases(&self, repo: &str) -> Vec<Release> {
        self.with(|s| s.repo(repo).releases.clone())
    }

    /// A tag without a release.
    pub fn add_tag(&self, repo: &str, tag: &str, sha: Option<&str>) {
        self.with(|s| s.add_tag(repo, tag, sha));
    }

    /// A hidden issue is `NotFound` and left out of lists and polls.
    pub fn hide_ticket(&self, repo: &str, number: i64, hidden: bool) {
        self.with(|s| s.hide_ticket(repo, number, hidden));
    }

    /// Stores the issue under its own number, as the e2e seed left it; an issue already there stays.
    pub fn put_issue(&self, repo: &str, issue: Issue) {
        self.with(|s| s.put_issue(repo, issue));
    }

    pub fn create_issue_as(&self, repo: &str, author: &str, issue: NewIssue) -> Issue {
        self.with(|s| s.create_issue(repo, Some(author), issue))
    }

    /// Every issue of every state, hidden ones included.
    #[must_use]
    pub fn issues(&self, repo: &str) -> Vec<Issue> {
        self.with(|s| s.issues(repo))
    }

    /// `login` must be a known user, else the answer is `Rejected` 422.
    pub fn assign(&self, repo: &str, number: i64, login: &str) -> Result<()> {
        self.with(|s| s.assign(repo, number, login))
    }

    /// Every pull request of every state.
    #[must_use]
    pub fn pull_requests(&self, repo: &str) -> Vec<PullRequest> {
        self.with(|s| s.pull_requests(repo))
    }

    pub fn pull_request_comments(&self, repo: &str, number: i64) -> Result<Vec<Comment>> {
        self.with(|s| s.pull_request_comments(repo, number))
    }

    /// Touches the pull request.
    pub fn set_mergeable(&self, repo: &str, number: i64, value: Option<bool>) -> Result<()> {
        self.with(|s| s.set_mergeable(repo, number, value))
    }

    pub fn set_draft(&self, repo: &str, number: i64, draft: bool) -> Result<()> {
        self.with(|s| s.set_draft(repo, number, draft))
    }

    /// Merges without any check, as a person would; returns the merge sha.
    pub fn merge(&self, repo: &str, number: i64) -> Result<String> {
        self.with(|s| s.merge(repo, number))
    }

    /// Closes the pull request when it is open.
    pub fn close_pull_request(&self, repo: &str, number: i64) -> Result<()> {
        self.with(|s| s.close_pull_request(repo, number))
    }

    pub fn fail(&self, failure: Failure) {
        self.with(|s| s.failures.push(failure));
    }

    pub fn clear_failures(&self) {
        self.with(|s| s.failures.clear());
    }

    /// Every trait call so far, oldest first.
    #[must_use]
    pub fn calls(&self) -> Vec<Call> {
        self.with(|s| s.calls.clone())
    }

    /// What `budget()` reports.
    pub fn set_budget(&self, budget: Option<Budget>) {
        self.with(|s| s.budget = budget);
    }
}
