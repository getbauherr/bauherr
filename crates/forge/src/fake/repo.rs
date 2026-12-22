use chrono::{DateTime, Utc};

use super::pulls::touch;
use super::state::{BranchData, Repo, State, not_found, rejected};
use crate::types::{Branch, FileListing, Repository, Result};

fn view(r: &Repo) -> Repository {
    Repository {
        full_name: r.name.clone(),
        default_branch: r.default_branch.clone(),
        url: format!("https://fake/{}", r.name),
    }
}

fn named(rest: &str, extensions: &[&str]) -> bool {
    !rest.contains('/')
        && extensions
            .iter()
            .any(|e| rest.strip_suffix(e).is_some_and(|stem| !stem.is_empty()))
}

/// `.github/ISSUE_TEMPLATE/*.yml|yaml` except `config.yml|yaml`, or `.gitlab/issue_templates/*.md`.
fn is_issue_form(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix(".github/ISSUE_TEMPLATE/") {
        return named(rest, &[".yml", ".yaml"]) && rest != "config.yml" && rest != "config.yaml";
    }
    path.strip_prefix(".gitlab/issue_templates/")
        .is_some_and(|rest| named(rest, &[".md"]))
}

fn tip<'a>(r: &'a Repo, git_ref: Option<&str>) -> Option<&'a BranchData> {
    let wanted = git_ref.unwrap_or(&r.default_branch);
    r.branches
        .get(wanted)
        .or_else(|| git_ref.and_then(|sha| r.branches.values().find(|b| b.sha == sha)))
}

impl State {
    pub fn list_repositories(&self) -> Vec<Repository> {
        self.repos.iter().map(view).collect()
    }

    pub fn get_repository(&mut self, repo: &str) -> Repository {
        view(self.repo(repo))
    }

    pub fn get_branch(&mut self, repo: &str, name: &str) -> Option<Branch> {
        self.repo(repo).branches.get(name).map(|b| Branch {
            name: name.to_owned(),
            sha: b.sha.clone(),
        })
    }

    pub fn create_branch(&mut self, repo: &str, name: &str, from: Option<&str>) -> Result<Branch> {
        let r = self.repo(repo);
        let source = from.unwrap_or(&r.default_branch);
        let Some(src) = r.branches.get(source).cloned() else {
            return Err(rejected(format!("no branch {source}"), 422));
        };
        if r.branches.contains_key(name) {
            return Err(rejected(format!("branch exists {name}"), 422));
        }
        let branch = Branch {
            name: name.to_owned(),
            sha: src.sha.clone(),
        };
        r.branches.insert(name.to_owned(), src);
        Ok(branch)
    }

    /// Writes the file on a new commit; pull requests from the branch lose `mergeable` and are touched.
    pub fn commit(
        &mut self,
        repo: &str,
        branch: &str,
        path: &str,
        content: &str,
    ) -> Result<String> {
        let (r, c, _) = self.split(repo);
        let Some(b) = r.branches.get_mut(branch) else {
            return Err(rejected(format!("no branch {branch}"), 422));
        };
        b.files.set(path, content);
        b.sha = format!("sha{}", c.next_seq());
        let (sha, snapshot) = (b.sha.clone(), b.files.clone());
        r.snapshots.insert(sha.clone(), snapshot);
        for pr in r.prs.iter_mut().filter(|p| p.head == branch) {
            pr.mergeable = None;
            touch(pr, c);
        }
        Ok(sha)
    }

    pub fn is_branch_protected(&mut self, repo: &str) -> Option<bool> {
        self.repo(repo).branch_protected
    }

    pub fn file_exists(&mut self, repo: &str, path: &str, git_ref: &str) -> bool {
        self.repo(repo)
            .branches
            .get(git_ref)
            .is_some_and(|b| b.files.get(path).is_some())
    }

    pub fn count_issue_forms(&mut self, repo: &str, git_ref: &str) -> u32 {
        let count = self.repo(repo).branches.get(git_ref).map_or(0, |b| {
            b.files
                .iter()
                .filter(|(path, _)| is_issue_form(path))
                .count()
        });
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    pub fn list_files(&mut self, repo: &str, git_ref: Option<&str>) -> Result<FileListing> {
        let r = self.repo(repo);
        let wanted = git_ref.unwrap_or(&r.default_branch);
        let b = r
            .branches
            .get(wanted)
            .ok_or_else(|| not_found(format!("no branch {wanted}")))?;
        Ok(FileListing {
            commit: b.sha.clone(),
            paths: b.files.iter().map(|(p, _)| p.to_owned()).collect(),
            truncated: false,
        })
    }

    pub fn get_file(&mut self, repo: &str, path: &str, git_ref: Option<&str>) -> Result<String> {
        let r = self.repo(repo);
        tip(r, git_ref)
            .and_then(|b| b.files.get(path))
            .map(str::to_owned)
            .ok_or_else(|| not_found(format!("no file {path}")))
    }

    pub fn get_commit_date(&mut self, repo: &str, sha: &str) -> DateTime<Utc> {
        self.repo(repo)
            .commit_dates
            .get(sha)
            .copied()
            .unwrap_or_default()
    }
}
