use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::types::{
    Branch, BranchMerge, Budget, Check, CloseReason, Comment, DeployStart, Deployment, FileListing,
    Issue, IssueRef, NewIssue, NewPullRequest, NewRelease, PullRequest, Release, Repository,
    Result,
};

/// Every call that leaves the forge unchanged. `repo` is `owner/name`, on GitLab `group/project`.
#[async_trait]
pub trait ForgeRead: Send + Sync {
    /// Login behind the token; `None` for a GitHub App.
    async fn whoami(&self) -> Result<Option<String>>;
    async fn user_exists(&self, login: &str) -> Result<bool>;
    /// Repositories the token can reach.
    async fn list_repositories(&self) -> Result<Vec<Repository>>;
    /// The rate-limit budget of this connection as last reported; `None` before the first answer that states one.
    fn budget(&self) -> Option<Budget>;

    async fn get_repository(&self, repo: &str) -> Result<Repository>;
    /// `None` when the branch does not exist.
    async fn get_branch(&self, repo: &str, name: &str) -> Result<Option<Branch>>;
    /// `None` when the token may not read the protection.
    async fn is_branch_protected(&self, repo: &str, branch: &str) -> Result<Option<bool>>;
    /// Names of the checks the forge requires on `branch`.
    async fn required_checks(&self, repo: &str, branch: &str) -> Result<Vec<String>>;
    /// Whether the token may push to `repo`.
    async fn can_write(&self, repo: &str) -> Result<bool>;
    async fn file_exists(&self, repo: &str, path: &str, git_ref: &str) -> Result<bool>;
    async fn count_issue_forms(&self, repo: &str, git_ref: &str) -> Result<u32>;
    /// The tree at `git_ref`, at the default branch when `None`.
    async fn list_files(&self, repo: &str, git_ref: Option<&str>) -> Result<FileListing>;
    /// The file as UTF-8 text, from the default branch when `git_ref` is `None`.
    async fn get_file(&self, repo: &str, path: &str, git_ref: Option<&str>) -> Result<String>;
    async fn get_commit_date(&self, repo: &str, sha: &str) -> Result<DateTime<Utc>>;

    async fn list_open_issues(&self, repo: &str) -> Result<Vec<IssueRef>>;
    async fn get_issue(&self, repo: &str, number: i64) -> Result<Issue>;
    /// Issues of any state changed at or after `since` (all when `None`), oldest change first. At least once:
    /// the issue changed exactly at `since` comes again.
    async fn poll_issues(&self, repo: &str, since: Option<DateTime<Utc>>) -> Result<Vec<IssueRef>>;
    /// Oldest first; only those changed at or after `since` when given.
    async fn list_issue_comments(
        &self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>>;

    async fn get_pull_request(&self, repo: &str, number: i64) -> Result<PullRequest>;
    /// One page, latest change first; `page` starts at 1.
    async fn list_open_pull_requests(
        &self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<PullRequest>>;
    async fn list_checks(&self, repo: &str, sha: &str) -> Result<Vec<Check>>;

    async fn list_tags(&self, repo: &str) -> Result<Vec<String>>;
    /// `None` when the tag does not exist.
    async fn tag_sha(&self, repo: &str, tag: &str) -> Result<Option<String>>;
    /// Published releases, newest first.
    async fn list_releases(&self, repo: &str) -> Result<Vec<Release>>;
    /// `None` when there is no published release of `tag`.
    async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<Option<Release>>;
    async fn latest_deployment(&self, repo: &str, environment: &str) -> Result<Option<Deployment>>;
    /// Whether the public https address `url` answers with commit `sha` at one of the usual version paths.
    async fn commit_endpoint(&self, repo: &str, url: &str, sha: &str) -> Result<bool>;
}

/// Every call that changes the forge.
#[async_trait]
pub trait ForgeWrite: Send + Sync {
    async fn create_issue(&self, repo: &str, issue: NewIssue) -> Result<Issue>;
    async fn comment_on_issue(&self, repo: &str, number: i64, body: &str) -> Result<Comment>;
    async fn update_issue_comment(
        &self,
        repo: &str,
        number: i64,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment>;
    async fn add_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()>;
    /// A label the issue does not carry is no error.
    async fn remove_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()>;
    async fn close_issue(&self, repo: &str, number: i64, reason: CloseReason) -> Result<()>;
    async fn reopen_issue(&self, repo: &str, number: i64) -> Result<()>;
    /// Refused when `child` already has a parent.
    async fn add_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()>;
    async fn remove_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()>;
    async fn add_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()>;
    async fn remove_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()>;

    async fn open_pull_request(&self, repo: &str, pull: NewPullRequest) -> Result<PullRequest>;
    /// A review that only comments: no approval, no inline comments.
    async fn review_pull_request(&self, repo: &str, number: i64, body: &str) -> Result<Comment>;
    async fn retarget_pull_request(&self, repo: &str, number: i64, base: &str) -> Result<()>;
    async fn mark_pull_request_ready(&self, repo: &str, number: i64) -> Result<()>;
    /// Squash merge, refused unless the head is still `expect_sha`. Returns the merge commit.
    async fn merge_pull_request(&self, repo: &str, number: i64, expect_sha: &str)
    -> Result<String>;
    /// Merges commit `head_sha` into `branch`.
    async fn merge_into_branch(
        &self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge>;

    /// Creates the tag and a draft release, or returns the release the tag already has. The `sha` of the
    /// result is where the tag really points.
    async fn draft_release(&self, repo: &str, release: NewRelease) -> Result<Release>;
    /// `id` is `Release::id`.
    async fn publish_release(&self, repo: &str, id: &str, body: &str) -> Result<Release>;
    async fn start_deploy(&self, repo: &str, deploy: DeployStart) -> Result<()>;
}

/// One connection to a forge, read and write.
pub trait Forge: ForgeRead + ForgeWrite {}

impl<T: ForgeRead + ForgeWrite + ?Sized> Forge for T {}
