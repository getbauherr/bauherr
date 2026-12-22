use super::state::{Counters, Files, Repo, State, not_found, rejected};
use crate::text::closing_issues;
use crate::types::{
    BranchMerge, Check, Comment, ForgeError, NewPullRequest, PullRequest, PullState, Result,
};

const DRAFT_REFUSAL: &str = "Pull Request is still a draft";
const CONFLICT_REFUSAL: &str = "merge commit cannot be cleanly created";

fn state_word(state: PullState) -> &'static str {
    match state {
        PullState::Open => "open",
        PullState::Closed => "closed",
        PullState::Merged => "merged",
    }
}

/// The pull request with the head commit of an open one read from its branch.
fn find(r: &mut Repo, number: i64) -> Result<&mut PullRequest> {
    let Repo { prs, branches, .. } = r;
    let pr = prs
        .iter_mut()
        .find(|p| p.number == number)
        .ok_or_else(|| not_found(format!("no PR {number}")))?;
    if pr.state == PullState::Open
        && let Some(branch) = branches.get(&pr.head)
    {
        pr.head_sha.clone_from(&branch.sha);
    }
    Ok(pr)
}

pub(super) fn touch(pr: &mut PullRequest, counters: &mut Counters) {
    pr.updated_at = counters.now();
    pr.closed_at = (pr.state != PullState::Open).then_some(pr.updated_at);
}

fn merge_block(pr: &PullRequest) -> Option<String> {
    if pr.state != PullState::Open {
        return Some(format!("PR {} is {}", pr.number, state_word(pr.state)));
    }
    if pr.draft {
        return Some(DRAFT_REFUSAL.to_owned());
    }
    (pr.mergeable == Some(false)).then(|| CONFLICT_REFUSAL.to_owned())
}

impl State {
    pub fn get_pull_request(&mut self, repo: &str, number: i64) -> Result<PullRequest> {
        find(self.repo(repo), number).cloned()
    }

    pub fn list_open_pull_requests(
        &mut self,
        repo: &str,
        page: u32,
        per_page: u32,
    ) -> Vec<PullRequest> {
        let mut open: Vec<PullRequest> = self
            .repo(repo)
            .prs
            .iter()
            .filter(|p| p.state == PullState::Open)
            .cloned()
            .collect();
        open.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then(b.number.cmp(&a.number))
        });
        let skip = page.saturating_sub(1) as usize * per_page as usize;
        open.into_iter()
            .skip(skip)
            .take(per_page as usize)
            .collect()
    }

    pub fn list_checks(&mut self, repo: &str, sha: &str) -> Vec<Check> {
        self.repo(repo).checks.get(sha).cloned().unwrap_or_default()
    }

    pub fn open_pull_request(&mut self, repo: &str, new: NewPullRequest) -> PullRequest {
        let acting = self.acting_as.clone();
        let (trusted, bot) = (
            self.options.is_trusted(&acting),
            self.options.is_bot(&acting),
        );
        let (r, c, _) = self.split(repo);
        r.issued += 1;
        let number = r.issued;
        let at = c.now();
        let pr = PullRequest {
            number,
            url: format!("https://github.com/{repo}/pull/{number}"),
            title: new.title,
            closes: closing_issues(&new.body),
            body: new.body,
            state: PullState::Open,
            head_sha: r.sha_of(&new.head),
            head: new.head,
            base: new.base,
            draft: false,
            author: acting,
            author_trusted: trusted,
            author_is_bot: bot,
            created_at: at,
            updated_at: at,
            closed_at: None,
            labels: Vec::new(),
            assignees: Vec::new(),
            mergeable: None,
            merge_sha: None,
        };
        r.prs.push(pr.clone());
        pr
    }

    fn post_pr_comment(&mut self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        let acting = self.acting_as.clone();
        let (r, c, _) = self.split(repo);
        find(r, number)?;
        let at = c.now();
        let comment = Comment {
            id: c.next_seq().to_string(),
            author: acting,
            body: body.to_owned(),
            created_at: at,
            updated_at: at,
        };
        r.pr_comments
            .entry(number)
            .or_default()
            .push(comment.clone());
        Ok(comment)
    }

    pub fn review_pull_request(&mut self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        self.post_pr_comment(repo, number, body)
    }

    pub fn pull_request_comments(&mut self, repo: &str, number: i64) -> Result<Vec<Comment>> {
        let r = self.repo(repo);
        find(r, number)?;
        Ok(r.pr_comments.get(&number).cloned().unwrap_or_default())
    }

    pub fn retarget_pull_request(&mut self, repo: &str, number: i64, base: &str) -> Result<()> {
        let pr = find(self.repo(repo), number)?;
        if pr.state != PullState::Open {
            return Err(rejected(
                format!("PR {number} is {}", state_word(pr.state)),
                422,
            ));
        }
        base.clone_into(&mut pr.base);
        Ok(())
    }

    pub fn mark_pull_request_ready(&mut self, repo: &str, number: i64) -> Result<()> {
        find(self.repo(repo), number)?.draft = false;
        Ok(())
    }

    pub fn set_draft(&mut self, repo: &str, number: i64, draft: bool) -> Result<()> {
        find(self.repo(repo), number)?.draft = draft;
        Ok(())
    }

    pub fn set_mergeable(
        &mut self,
        repo: &str,
        number: i64,
        mergeable: Option<bool>,
    ) -> Result<()> {
        let (r, c, _) = self.split(repo);
        let pr = r.pr_mut(number)?;
        pr.mergeable = mergeable;
        touch(pr, c);
        Ok(())
    }

    pub fn merge_pull_request(
        &mut self,
        repo: &str,
        number: i64,
        expect_sha: &str,
    ) -> Result<String> {
        let (r, _, _) = self.split(repo);
        let pr = find(r, number)?;
        if let Some(reason) = merge_block(pr) {
            return Err(ForgeError::merge_refused(reason));
        }
        let head = pr.head.clone();
        if !expect_sha.is_empty() && expect_sha != r.sha_of(&head) {
            return Err(ForgeError::merge_refused(format!("PR {number} head moved")));
        }
        self.merge(repo, number)
    }

    /// Merges without any check, as a person would.
    pub fn merge(&mut self, repo: &str, number: i64) -> Result<String> {
        let (r, c, _) = self.split(repo);
        let pr = r.pr_mut(number)?;
        pr.state = PullState::Merged;
        touch(pr, c);
        let sha = format!("merge{}", c.next_seq());
        pr.merge_sha = Some(sha.clone());
        Ok(sha)
    }

    pub fn close_pull_request(&mut self, repo: &str, number: i64) -> Result<()> {
        let (r, c, _) = self.split(repo);
        let pr = find(r, number)?;
        if pr.state == PullState::Open {
            pr.state = PullState::Closed;
            touch(pr, c);
        }
        Ok(())
    }

    pub fn pull_requests(&mut self, repo: &str) -> Vec<PullRequest> {
        self.repo(repo).prs.clone()
    }

    pub fn merge_into_branch(
        &mut self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge> {
        let (r, c, _) = self.split(repo);
        let (Some(head), true) = (
            r.snapshots.get(head_sha).cloned(),
            r.branches.contains_key(branch),
        ) else {
            return Err(not_found(format!(
                "no branch {branch} or commit {head_sha}"
            )));
        };
        let Some(target) = r.branches.get_mut(branch) else {
            return Err(not_found(format!("no branch {branch}")));
        };
        let blocked = r
            .prs
            .iter()
            .any(|p| p.head_sha == head_sha && p.mergeable == Some(false));
        let differs = head
            .iter()
            .any(|(path, content)| target.files.get(path).is_some_and(|t| t != content));
        if blocked || differs {
            return Ok(BranchMerge::Conflict);
        }
        if head
            .iter()
            .all(|(path, content)| target.files.get(path) == Some(content))
        {
            return Ok(BranchMerge::Merged {
                sha: target.sha.clone(),
            });
        }
        for (path, content) in head.iter() {
            target.files.set(path, content);
        }
        target.sha = format!("sha{}", c.next_seq());
        let snapshot: Files = target.files.clone();
        let sha = target.sha.clone();
        r.snapshots.insert(sha.clone(), snapshot);
        Ok(BranchMerge::Merged { sha })
    }
}
