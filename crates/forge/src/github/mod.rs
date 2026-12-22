//! The GitHub driver: REST v3 plus one GraphQL mutation.

pub mod auth;
mod issues;
mod pulls;
mod releases;
mod repo;
mod wire;

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

pub use auth::Auth;

use crate::http::{Dialect, Http, Options, Shared};
use crate::port::{ForgeRead, ForgeWrite};
use crate::types::{
    Branch, BranchMerge, Budget, Check, CloseReason, Comment, DeployStart, Deployment, FileListing,
    ForgeError, ForgeKind, Issue, IssueRef, NewIssue, NewPullRequest, NewRelease, PullRequest,
    Release, Repository, Result,
};

pub struct GithubConfig {
    /// API root, `https://api.github.com` when `None`; a GitHub Enterprise Server sets its own.
    pub api_url: Option<String>,
    pub auth: Auth,
    pub options: Options,
}

pub struct Github {
    http: Http,
    auth: Arc<Auth>,
}

struct GithubDialect {
    base: String,
    auth: Arc<Auth>,
}

#[async_trait]
impl Dialect for GithubDialect {
    fn kind(&self) -> ForgeKind {
        ForgeKind::Github
    }

    fn base(&self) -> &str {
        &self.base
    }

    fn etag(&self) -> bool {
        true
    }

    async fn headers(&self) -> Result<Vec<(&'static str, String)>> {
        Ok(vec![
            (
                "authorization",
                format!("Bearer {}", self.auth.token().await?),
            ),
            ("accept", "application/vnd.github+json".to_owned()),
            ("x-github-api-version", "2022-11-28".to_owned()),
            ("user-agent", "bauherr".to_owned()),
        ])
    }
}

/// `None` for a 404, every other error stays.
fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ForgeError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

impl Github {
    #[must_use]
    pub fn new(config: GithubConfig, shared: Arc<Shared>) -> Self {
        let auth = Arc::new(config.auth);
        let dialect = GithubDialect {
            base: config.api_url.unwrap_or_else(|| auth::API_URL.to_owned()),
            auth: Arc::clone(&auth),
        };
        Self {
            http: Http::new(Arc::new(dialect), shared, config.options),
            auth,
        }
    }

    /// The credential of this connection, also the git password.
    #[must_use]
    pub fn auth(&self) -> &Auth {
        &self.auth
    }
}

#[async_trait]
impl ForgeRead for Github {
    async fn whoami(&self) -> Result<Option<String>> {
        self.whoami().await
    }

    async fn user_exists(&self, login: &str) -> Result<bool> {
        self.user_exists(login).await
    }

    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        self.list_repositories().await
    }

    fn budget(&self) -> Option<Budget> {
        self.http.budget()
    }

    async fn get_repository(&self, repo: &str) -> Result<Repository> {
        self.get_repository(repo).await
    }

    async fn get_branch(&self, repo: &str, name: &str) -> Result<Option<Branch>> {
        self.get_branch(repo, name).await
    }

    async fn is_branch_protected(&self, repo: &str, branch: &str) -> Result<Option<bool>> {
        self.is_branch_protected(repo, branch).await
    }

    async fn required_checks(&self, repo: &str, branch: &str) -> Result<Vec<String>> {
        self.required_checks(repo, branch).await
    }

    async fn can_write(&self, repo: &str) -> Result<bool> {
        self.can_write(repo).await
    }

    async fn file_exists(&self, repo: &str, path: &str, git_ref: &str) -> Result<bool> {
        self.file_exists(repo, path, git_ref).await
    }

    async fn count_issue_forms(&self, repo: &str, git_ref: &str) -> Result<u32> {
        self.count_issue_forms(repo, git_ref).await
    }

    async fn list_files(&self, repo: &str, git_ref: Option<&str>) -> Result<FileListing> {
        self.list_files(repo, git_ref).await
    }

    async fn get_file(&self, repo: &str, path: &str, git_ref: Option<&str>) -> Result<String> {
        self.get_file(repo, path, git_ref).await
    }

    async fn get_commit_date(&self, repo: &str, sha: &str) -> Result<DateTime<Utc>> {
        self.get_commit_date(repo, sha).await
    }

    async fn list_open_issues(&self, repo: &str) -> Result<Vec<IssueRef>> {
        self.list_open_issues(repo).await
    }

    async fn get_issue(&self, repo: &str, number: i64) -> Result<Issue> {
        self.get_issue(repo, number).await
    }

    async fn poll_issues(&self, repo: &str, since: Option<DateTime<Utc>>) -> Result<Vec<IssueRef>> {
        self.poll_issues(repo, since).await
    }

    async fn list_issue_comments(
        &self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        self.list_issue_comments(repo, number, since).await
    }

    async fn get_pull_request(&self, repo: &str, number: i64) -> Result<PullRequest> {
        self.get_pull_request(repo, number).await
    }

    async fn list_open_pull_requests(
        &self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<PullRequest>> {
        self.list_open_pull_requests(repo, page, per_page).await
    }

    async fn list_checks(&self, repo: &str, sha: &str) -> Result<Vec<Check>> {
        self.list_checks(repo, sha).await
    }

    async fn list_tags(&self, repo: &str) -> Result<Vec<String>> {
        self.list_tags(repo).await
    }

    async fn tag_sha(&self, repo: &str, tag: &str) -> Result<Option<String>> {
        self.tag_sha(repo, tag).await
    }

    async fn list_releases(&self, repo: &str) -> Result<Vec<Release>> {
        self.list_releases(repo).await
    }

    async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<Option<Release>> {
        self.release_by_tag(repo, tag).await
    }

    async fn latest_deployment(&self, repo: &str, environment: &str) -> Result<Option<Deployment>> {
        self.latest_deployment(repo, environment).await
    }

    async fn commit_endpoint(&self, _repo: &str, url: &str, sha: &str) -> Result<bool> {
        Ok(crate::probe::commit(url, sha).await)
    }
}

#[async_trait]
impl ForgeWrite for Github {
    async fn create_issue(&self, repo: &str, issue: NewIssue) -> Result<Issue> {
        self.create_issue(repo, issue).await
    }

    async fn comment_on_issue(&self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        self.comment_on_issue(repo, number, body).await
    }

    async fn update_issue_comment(
        &self,
        repo: &str,
        _number: i64,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment> {
        self.update_issue_comment(repo, comment_id, body).await
    }

    async fn add_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        self.add_labels(repo, number, labels).await
    }

    async fn remove_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        self.remove_labels(repo, number, labels).await
    }

    async fn close_issue(&self, repo: &str, number: i64, reason: CloseReason) -> Result<()> {
        self.close_issue(repo, number, reason).await
    }

    async fn reopen_issue(&self, repo: &str, number: i64) -> Result<()> {
        self.reopen_issue(repo, number).await
    }

    async fn add_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.add_sub_issue(repo, parent, child).await
    }

    async fn remove_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.remove_sub_issue(repo, parent, child).await
    }

    async fn add_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        self.add_blocked_by(repo, number, blocker).await
    }

    async fn remove_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        self.remove_blocked_by(repo, number, blocker).await
    }

    async fn open_pull_request(&self, repo: &str, pull: NewPullRequest) -> Result<PullRequest> {
        self.open_pull_request(repo, pull).await
    }

    async fn review_pull_request(&self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        self.review_pull_request(repo, number, body).await
    }

    async fn retarget_pull_request(&self, repo: &str, number: i64, base: &str) -> Result<()> {
        self.retarget_pull_request(repo, number, base).await
    }

    async fn mark_pull_request_ready(&self, repo: &str, number: i64) -> Result<()> {
        self.mark_pull_request_ready(repo, number).await
    }

    async fn merge_pull_request(
        &self,
        repo: &str,
        number: i64,
        expect_sha: &str,
    ) -> Result<String> {
        self.merge_pull_request(repo, number, expect_sha).await
    }

    async fn merge_into_branch(
        &self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge> {
        self.merge_into_branch(repo, branch, head_sha).await
    }

    async fn draft_release(&self, repo: &str, release: NewRelease) -> Result<Release> {
        self.draft_release(repo, release).await
    }

    async fn publish_release(&self, repo: &str, id: &str, body: &str) -> Result<Release> {
        self.publish_release(repo, id, body).await
    }

    async fn start_deploy(&self, repo: &str, deploy: DeployStart) -> Result<()> {
        self.start_deploy(repo, deploy).await
    }
}
