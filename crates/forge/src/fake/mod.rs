mod hooks;
mod issues;
mod pulls;
mod releases;
mod repo;
mod state;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::port::{ForgeRead, ForgeWrite};
use crate::types::{
    Branch, BranchMerge, Budget, Check, CloseReason, Comment, DeployStart, Deployment, FileListing,
    ForgeError, Issue, IssueRef, NewIssue, NewPullRequest, NewRelease, PullRequest, Release,
    Repository, Result,
};

#[derive(Debug, Clone, Default)]
pub struct FakeOptions {
    /// Author of issues created through the trait; `fake` when `None`.
    pub user: Option<String>,
    /// Logins `user_exists` knows; only `user` when `None`.
    pub users: Option<Vec<String>>,
    /// Logins whose issues count as trusted; everyone when `None`.
    pub trusted: Option<Vec<String>>,
    pub bots: Vec<String>,
    /// Real time instead of the counting clock.
    pub wall_clock: bool,
}

/// In-memory forge for tests and the e2e seed. Behaviour: `port/design/forge.md` section 4.
#[derive(Debug, Default)]
pub struct FakeForge {
    options: FakeOptions,
}

impl FakeForge {
    #[must_use]
    pub fn new(options: FakeOptions) -> Self {
        Self { options }
    }

    #[must_use]
    pub fn options(&self) -> &FakeOptions {
        &self.options
    }
}

fn unported<T>(op: &str) -> Result<T> {
    Err(ForgeError::Unexpected {
        message: format!("fake forge: {op} is not ported yet"),
    })
}

#[async_trait]
impl ForgeRead for FakeForge {
    async fn whoami(&self) -> Result<Option<String>> {
        unported("whoami")
    }
    async fn user_exists(&self, _login: &str) -> Result<bool> {
        unported("user_exists")
    }
    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        unported("list_repositories")
    }
    fn budget(&self) -> Option<Budget> {
        None
    }
    async fn get_repository(&self, _repo: &str) -> Result<Repository> {
        unported("get_repository")
    }
    async fn get_branch(&self, _repo: &str, _name: &str) -> Result<Option<Branch>> {
        unported("get_branch")
    }
    async fn is_branch_protected(&self, _repo: &str, _branch: &str) -> Result<Option<bool>> {
        unported("is_branch_protected")
    }
    async fn required_checks(&self, _repo: &str, _branch: &str) -> Result<Vec<String>> {
        unported("required_checks")
    }
    async fn can_write(&self, _repo: &str) -> Result<bool> {
        unported("can_write")
    }
    async fn file_exists(&self, _repo: &str, _path: &str, _git_ref: &str) -> Result<bool> {
        unported("file_exists")
    }
    async fn count_issue_forms(&self, _repo: &str, _git_ref: &str) -> Result<u32> {
        unported("count_issue_forms")
    }
    async fn list_files(&self, _repo: &str, _git_ref: Option<&str>) -> Result<FileListing> {
        unported("list_files")
    }
    async fn get_file(&self, _repo: &str, _path: &str, _git_ref: Option<&str>) -> Result<String> {
        unported("get_file")
    }
    async fn get_commit_date(&self, _repo: &str, _sha: &str) -> Result<DateTime<Utc>> {
        unported("get_commit_date")
    }
    async fn list_open_issues(&self, _repo: &str) -> Result<Vec<IssueRef>> {
        unported("list_open_issues")
    }
    async fn get_issue(&self, _repo: &str, _number: i64) -> Result<Issue> {
        unported("get_issue")
    }
    async fn poll_issues(
        &self,
        _repo: &str,
        _since: Option<DateTime<Utc>>,
    ) -> Result<Vec<IssueRef>> {
        unported("poll_issues")
    }
    async fn list_issue_comments(
        &self,
        _repo: &str,
        _number: i64,
        _since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        unported("list_issue_comments")
    }
    async fn get_pull_request(&self, _repo: &str, _number: i64) -> Result<PullRequest> {
        unported("get_pull_request")
    }
    async fn list_open_pull_requests(
        &self,
        _repo: &str,
        _page: u32,
        _per_page: u32,
    ) -> Result<Vec<PullRequest>> {
        unported("list_open_pull_requests")
    }
    async fn list_checks(&self, _repo: &str, _sha: &str) -> Result<Vec<Check>> {
        unported("list_checks")
    }
    async fn list_tags(&self, _repo: &str) -> Result<Vec<String>> {
        unported("list_tags")
    }
    async fn tag_sha(&self, _repo: &str, _tag: &str) -> Result<Option<String>> {
        unported("tag_sha")
    }
    async fn list_releases(&self, _repo: &str) -> Result<Vec<Release>> {
        unported("list_releases")
    }
    async fn release_by_tag(&self, _repo: &str, _tag: &str) -> Result<Option<Release>> {
        unported("release_by_tag")
    }
    async fn latest_deployment(
        &self,
        _repo: &str,
        _environment: &str,
    ) -> Result<Option<Deployment>> {
        unported("latest_deployment")
    }
    async fn commit_endpoint(&self, _repo: &str, _url: &str, _sha: &str) -> Result<bool> {
        unported("commit_endpoint")
    }
}

#[async_trait]
impl ForgeWrite for FakeForge {
    async fn create_issue(&self, _repo: &str, _issue: NewIssue) -> Result<Issue> {
        unported("create_issue")
    }
    async fn comment_on_issue(&self, _repo: &str, _number: i64, _body: &str) -> Result<Comment> {
        unported("comment_on_issue")
    }
    async fn update_issue_comment(
        &self,
        _repo: &str,
        _number: i64,
        _comment_id: &str,
        _body: &str,
    ) -> Result<Comment> {
        unported("update_issue_comment")
    }
    async fn add_labels(&self, _repo: &str, _number: i64, _labels: &[String]) -> Result<()> {
        unported("add_labels")
    }
    async fn remove_labels(&self, _repo: &str, _number: i64, _labels: &[String]) -> Result<()> {
        unported("remove_labels")
    }
    async fn close_issue(&self, _repo: &str, _number: i64, _reason: CloseReason) -> Result<()> {
        unported("close_issue")
    }
    async fn reopen_issue(&self, _repo: &str, _number: i64) -> Result<()> {
        unported("reopen_issue")
    }
    async fn add_sub_issue(&self, _repo: &str, _parent: i64, _child: i64) -> Result<()> {
        unported("add_sub_issue")
    }
    async fn remove_sub_issue(&self, _repo: &str, _parent: i64, _child: i64) -> Result<()> {
        unported("remove_sub_issue")
    }
    async fn add_blocked_by(&self, _repo: &str, _number: i64, _blocker: i64) -> Result<()> {
        unported("add_blocked_by")
    }
    async fn remove_blocked_by(&self, _repo: &str, _number: i64, _blocker: i64) -> Result<()> {
        unported("remove_blocked_by")
    }
    async fn open_pull_request(&self, _repo: &str, _pull: NewPullRequest) -> Result<PullRequest> {
        unported("open_pull_request")
    }
    async fn review_pull_request(&self, _repo: &str, _number: i64, _body: &str) -> Result<Comment> {
        unported("review_pull_request")
    }
    async fn retarget_pull_request(&self, _repo: &str, _number: i64, _base: &str) -> Result<()> {
        unported("retarget_pull_request")
    }
    async fn mark_pull_request_ready(&self, _repo: &str, _number: i64) -> Result<()> {
        unported("mark_pull_request_ready")
    }
    async fn merge_pull_request(
        &self,
        _repo: &str,
        _number: i64,
        _expect_sha: &str,
    ) -> Result<String> {
        unported("merge_pull_request")
    }
    async fn merge_into_branch(
        &self,
        _repo: &str,
        _branch: &str,
        _head_sha: &str,
    ) -> Result<BranchMerge> {
        unported("merge_into_branch")
    }
    async fn draft_release(&self, _repo: &str, _release: NewRelease) -> Result<Release> {
        unported("draft_release")
    }
    async fn publish_release(&self, _repo: &str, _id: &str, _body: &str) -> Result<Release> {
        unported("publish_release")
    }
    async fn start_deploy(&self, _repo: &str, _deploy: DeployStart) -> Result<()> {
        unported("start_deploy")
    }
}
