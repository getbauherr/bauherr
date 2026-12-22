mod hooks;
mod issues;
mod pulls;
mod record;
mod releases;
mod repo;
mod state;

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use chrono::{DateTime, Utc};

pub use self::record::{Call, Failure, Op};
use self::state::State;
use crate::port::{ForgeRead, ForgeWrite};
use crate::types::{
    Branch, BranchMerge, Budget, Check, CloseReason, Comment, DeployStart, Deployment, FileListing,
    Issue, IssueRef, NewIssue, NewPullRequest, NewRelease, PullRequest, Release, Repository,
    Result,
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
    /// Parent and blockers live in a block at the end of the issue body, and closing adds a reason label,
    /// as on a forge without native relations.
    pub body_convention: bool,
}

impl FakeOptions {
    fn users(&self) -> Vec<String> {
        self.users
            .clone()
            .unwrap_or_else(|| vec![self.user.clone().unwrap_or_else(|| "fake".to_owned())])
    }

    fn is_trusted(&self, login: &str) -> bool {
        self.trusted
            .as_ref()
            .is_none_or(|t| t.iter().any(|l| l == login))
    }

    fn is_bot(&self, login: &str) -> bool {
        self.bots.iter().any(|l| l == login)
    }
}

/// In-memory forge for tests and the e2e seed. Behaviour: `port/design/forge.md` section 4.
#[derive(Debug)]
pub struct FakeForge {
    state: Mutex<State>,
}

impl Default for FakeForge {
    fn default() -> Self {
        Self::new(FakeOptions::default())
    }
}

impl FakeForge {
    #[must_use]
    pub fn new(options: FakeOptions) -> Self {
        Self {
            state: Mutex::new(State::new(options)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records the call, applies a matching [`Failure`], else runs `f`.
    fn run<T>(
        &self,
        op: Op,
        repo: &str,
        key: Option<String>,
        f: impl FnOnce(&mut State) -> Result<T>,
    ) -> Result<T> {
        let mut state = self.lock();
        let failure = state.take_failure(op, repo, key.as_deref());
        state.calls.push(Call {
            op,
            repo: repo.to_owned(),
            key,
        });
        match failure {
            None => f(&mut state),
            Some(failure) if !failure.after_effect => Err(failure.error),
            Some(failure) => {
                f(&mut state)?;
                Err(failure.error)
            }
        }
    }
}

#[async_trait]
impl ForgeRead for FakeForge {
    async fn whoami(&self) -> Result<Option<String>> {
        self.run(Op::Whoami, "", None, |_| Ok(Some("factory".to_owned())))
    }
    async fn user_exists(&self, login: &str) -> Result<bool> {
        self.run(Op::UserExists, "", Some(login.to_owned()), |s| {
            Ok(s.options.users().iter().any(|u| u == login))
        })
    }
    async fn list_repositories(&self) -> Result<Vec<Repository>> {
        self.run(
            Op::ListRepositories,
            "",
            None,
            |s| Ok(s.list_repositories()),
        )
    }
    fn budget(&self) -> Option<Budget> {
        self.lock().budget.clone()
    }
    async fn get_repository(&self, repo: &str) -> Result<Repository> {
        self.run(
            Op::GetRepository,
            repo,
            None,
            |s| Ok(s.get_repository(repo)),
        )
    }
    async fn get_branch(&self, repo: &str, name: &str) -> Result<Option<Branch>> {
        self.run(Op::GetBranch, repo, Some(name.to_owned()), |s| {
            Ok(s.get_branch(repo, name))
        })
    }
    async fn is_branch_protected(&self, repo: &str, branch: &str) -> Result<Option<bool>> {
        self.run(Op::IsBranchProtected, repo, Some(branch.to_owned()), |s| {
            Ok(s.is_branch_protected(repo))
        })
    }
    async fn required_checks(&self, repo: &str, branch: &str) -> Result<Vec<String>> {
        self.run(Op::RequiredChecks, repo, Some(branch.to_owned()), |s| {
            Ok(s.repo(repo).required_checks.clone())
        })
    }
    async fn can_write(&self, repo: &str) -> Result<bool> {
        self.run(Op::CanWrite, repo, None, |s| Ok(s.repo(repo).can_write))
    }
    async fn file_exists(&self, repo: &str, path: &str, git_ref: &str) -> Result<bool> {
        self.run(Op::FileExists, repo, Some(path.to_owned()), |s| {
            Ok(s.file_exists(repo, path, git_ref))
        })
    }
    async fn count_issue_forms(&self, repo: &str, git_ref: &str) -> Result<u32> {
        self.run(Op::CountIssueForms, repo, Some(git_ref.to_owned()), |s| {
            Ok(s.count_issue_forms(repo, git_ref))
        })
    }
    async fn list_files(&self, repo: &str, git_ref: Option<&str>) -> Result<FileListing> {
        self.run(Op::ListFiles, repo, git_ref.map(str::to_owned), |s| {
            s.list_files(repo, git_ref)
        })
    }
    async fn get_file(&self, repo: &str, path: &str, git_ref: Option<&str>) -> Result<String> {
        self.run(Op::GetFile, repo, Some(path.to_owned()), |s| {
            s.get_file(repo, path, git_ref)
        })
    }
    async fn get_commit_date(&self, repo: &str, sha: &str) -> Result<DateTime<Utc>> {
        self.run(Op::GetCommitDate, repo, Some(sha.to_owned()), |s| {
            Ok(s.get_commit_date(repo, sha))
        })
    }
    async fn list_open_issues(&self, repo: &str) -> Result<Vec<IssueRef>> {
        self.run(Op::ListOpenIssues, repo, None, |s| {
            Ok(s.list_open_issues(repo))
        })
    }
    async fn get_issue(&self, repo: &str, number: i64) -> Result<Issue> {
        self.run(Op::GetIssue, repo, Some(number.to_string()), |s| {
            s.get_issue(repo, number)
        })
    }
    async fn poll_issues(&self, repo: &str, since: Option<DateTime<Utc>>) -> Result<Vec<IssueRef>> {
        self.run(Op::PollIssues, repo, None, |s| {
            Ok(s.poll_issues(repo, since))
        })
    }
    async fn list_issue_comments(
        &self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        self.run(Op::ListIssueComments, repo, Some(number.to_string()), |s| {
            s.list_issue_comments(repo, number, since)
        })
    }
    async fn get_pull_request(&self, repo: &str, number: i64) -> Result<PullRequest> {
        self.run(Op::GetPullRequest, repo, Some(number.to_string()), |s| {
            s.get_pull_request(repo, number)
        })
    }
    async fn list_open_pull_requests(
        &self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<PullRequest>> {
        self.run(Op::ListOpenPullRequests, repo, None, |s| {
            Ok(s.list_open_pull_requests(repo, page, per_page))
        })
    }
    async fn list_checks(&self, repo: &str, sha: &str) -> Result<Vec<Check>> {
        self.run(Op::ListChecks, repo, Some(sha.to_owned()), |s| {
            Ok(s.list_checks(repo, sha))
        })
    }
    async fn list_tags(&self, repo: &str) -> Result<Vec<String>> {
        self.run(Op::ListTags, repo, None, |s| Ok(s.list_tags(repo)))
    }
    async fn tag_sha(&self, repo: &str, tag: &str) -> Result<Option<String>> {
        self.run(Op::TagSha, repo, Some(tag.to_owned()), |s| {
            Ok(s.tag_sha(repo, tag))
        })
    }
    async fn list_releases(&self, repo: &str) -> Result<Vec<Release>> {
        self.run(Op::ListReleases, repo, None, |s| Ok(s.list_releases(repo)))
    }
    async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<Option<Release>> {
        self.run(Op::ReleaseByTag, repo, Some(tag.to_owned()), |s| {
            Ok(s.release_by_tag(repo, tag))
        })
    }
    async fn latest_deployment(&self, repo: &str, environment: &str) -> Result<Option<Deployment>> {
        self.run(
            Op::LatestDeployment,
            repo,
            Some(environment.to_owned()),
            |s| Ok(s.repo(repo).deployments.get(environment).cloned()),
        )
    }
    async fn commit_endpoint(&self, repo: &str, _url: &str, sha: &str) -> Result<bool> {
        self.run(Op::CommitEndpoint, repo, Some(sha.to_owned()), |s| {
            Ok(s.repo(repo).commit_endpoint)
        })
    }
}

#[async_trait]
impl ForgeWrite for FakeForge {
    async fn create_issue(&self, repo: &str, issue: NewIssue) -> Result<Issue> {
        self.run(Op::CreateIssue, repo, None, |s| {
            Ok(s.create_issue(repo, None, issue))
        })
    }
    async fn comment_on_issue(&self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        self.run(Op::CommentOnIssue, repo, Some(number.to_string()), |s| {
            s.comment_on_issue(repo, number, body)
        })
    }
    async fn update_issue_comment(
        &self,
        repo: &str,
        number: i64,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment> {
        self.run(
            Op::UpdateIssueComment,
            repo,
            Some(number.to_string()),
            |s| s.update_issue_comment(repo, number, comment_id, body),
        )
    }
    async fn add_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        self.run(Op::AddLabels, repo, Some(number.to_string()), |s| {
            s.add_labels(repo, number, labels)
        })
    }
    async fn remove_labels(&self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        self.run(Op::RemoveLabels, repo, Some(number.to_string()), |s| {
            s.remove_labels(repo, number, labels)
        })
    }
    async fn close_issue(&self, repo: &str, number: i64, reason: CloseReason) -> Result<()> {
        self.run(Op::CloseIssue, repo, Some(number.to_string()), |s| {
            s.close_issue(repo, number, reason)
        })
    }
    async fn reopen_issue(&self, repo: &str, number: i64) -> Result<()> {
        self.run(Op::ReopenIssue, repo, Some(number.to_string()), |s| {
            s.reopen_issue(repo, number)
        })
    }
    async fn add_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.run(Op::AddSubIssue, repo, Some(child.to_string()), |s| {
            s.add_sub_issue(repo, parent, child)
        })
    }
    async fn remove_sub_issue(&self, repo: &str, parent: i64, child: i64) -> Result<()> {
        self.run(Op::RemoveSubIssue, repo, Some(child.to_string()), |s| {
            s.remove_sub_issue(repo, parent, child)
        })
    }
    async fn add_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        self.run(Op::AddBlockedBy, repo, Some(number.to_string()), |s| {
            s.add_blocked_by(repo, number, blocker)
        })
    }
    async fn remove_blocked_by(&self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        self.run(Op::RemoveBlockedBy, repo, Some(number.to_string()), |s| {
            s.remove_blocked_by(repo, number, blocker)
        })
    }
    async fn open_pull_request(&self, repo: &str, pull: NewPullRequest) -> Result<PullRequest> {
        self.run(Op::OpenPullRequest, repo, Some(pull.head.clone()), |s| {
            Ok(s.open_pull_request(repo, pull))
        })
    }
    async fn review_pull_request(&self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        self.run(Op::ReviewPullRequest, repo, Some(number.to_string()), |s| {
            s.review_pull_request(repo, number, body)
        })
    }
    async fn retarget_pull_request(&self, repo: &str, number: i64, base: &str) -> Result<()> {
        self.run(
            Op::RetargetPullRequest,
            repo,
            Some(number.to_string()),
            |s| s.retarget_pull_request(repo, number, base),
        )
    }
    async fn mark_pull_request_ready(&self, repo: &str, number: i64) -> Result<()> {
        self.run(
            Op::MarkPullRequestReady,
            repo,
            Some(number.to_string()),
            |s| s.mark_pull_request_ready(repo, number),
        )
    }
    async fn merge_pull_request(
        &self,
        repo: &str,
        number: i64,
        expect_sha: &str,
    ) -> Result<String> {
        self.run(Op::MergePullRequest, repo, Some(number.to_string()), |s| {
            s.merge_pull_request(repo, number, expect_sha)
        })
    }
    async fn merge_into_branch(
        &self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge> {
        self.run(Op::MergeIntoBranch, repo, Some(branch.to_owned()), |s| {
            s.merge_into_branch(repo, branch, head_sha)
        })
    }
    async fn draft_release(&self, repo: &str, release: NewRelease) -> Result<Release> {
        self.run(Op::DraftRelease, repo, Some(release.tag.clone()), |s| {
            Ok(s.draft_release(repo, release))
        })
    }
    async fn publish_release(&self, repo: &str, id: &str, body: &str) -> Result<Release> {
        self.run(Op::PublishRelease, repo, Some(id.to_owned()), |s| {
            s.publish_release(repo, id, body)
        })
    }
    async fn start_deploy(&self, repo: &str, deploy: DeployStart) -> Result<()> {
        self.run(Op::StartDeploy, repo, Some(deploy.git_ref.clone()), |s| {
            s.start_deploy(repo, deploy);
            Ok(())
        })
    }
}
