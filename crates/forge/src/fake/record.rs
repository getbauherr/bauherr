use crate::types::ForgeError;

/// One variant per method of `ForgeRead` and `ForgeWrite`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    Whoami,
    UserExists,
    ListRepositories,
    GetRepository,
    GetBranch,
    IsBranchProtected,
    RequiredChecks,
    CanWrite,
    FileExists,
    CountIssueForms,
    ListFiles,
    GetFile,
    GetCommitDate,
    ListOpenIssues,
    GetIssue,
    PollIssues,
    ListIssueComments,
    GetPullRequest,
    ListOpenPullRequests,
    ListChecks,
    ListTags,
    TagSha,
    ListReleases,
    ReleaseByTag,
    LatestDeployment,
    CommitEndpoint,
    CreateIssue,
    CommentOnIssue,
    UpdateIssueComment,
    AddLabels,
    RemoveLabels,
    CloseIssue,
    ReopenIssue,
    AddSubIssue,
    RemoveSubIssue,
    AddBlockedBy,
    RemoveBlockedBy,
    OpenPullRequest,
    ReviewPullRequest,
    RetargetPullRequest,
    MarkPullRequestReady,
    MergePullRequest,
    MergeIntoBranch,
    DraftRelease,
    PublishRelease,
    StartDeploy,
}

/// An error the fake answers with instead of, or after, the real work.
#[derive(Debug, Clone)]
pub struct Failure {
    pub op: Op,
    pub error: ForgeError,
    /// Only calls on this repository; every repository when `None`.
    pub repo: Option<String>,
    /// Only calls whose key is this number; see [`Call::key`].
    pub number: Option<i64>,
    /// Calls it fails before it is spent; every call when `None`.
    pub times: Option<u32>,
    /// Do the work first, then answer with the error: the forge did it but the answer was lost.
    pub after_effect: bool,
}

/// A trait method call the fake received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub op: Op,
    /// Empty for calls that name no repository.
    pub repo: String,
    /// The number, sha, path, branch, tag or login the call is about.
    pub key: Option<String>,
}
