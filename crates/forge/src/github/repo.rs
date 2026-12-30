use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::wire::{
    Named, RefObject, Rule, Sha, Tree, User, WireBranch, WireCommit, WireFile, WireRepo, enc,
    encode_path,
};
use super::{Github, optional};
use crate::http::Call;
use crate::types::{Branch, BranchMerge, FileListing, ForgeError, Repository, Result};

const RULES_NOT_IN_PLAN: &str = "Upgrade to GitHub";
const LENIENT_BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn decode_content(data: &str) -> String {
    let mut clean: Vec<u8> = data
        .bytes()
        .filter_map(|b| match b {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b if b.is_ascii_alphanumeric() || b == b'+' || b == b'/' => Some(b),
            _ => None,
        })
        .collect();
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    let bytes = LENIENT_BASE64.decode(clean).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn is_issue_form(name: &str) -> bool {
    let stem = name
        .strip_suffix(".yml")
        .or_else(|| name.strip_suffix(".yaml"));
    stem.is_some_and(|s| !s.is_empty()) && !matches!(name, "config.yml" | "config.yaml")
}

impl Github {
    pub(super) async fn whoami(&self) -> Result<Option<String>> {
        if self.auth.is_app() {
            return Ok(None);
        }
        let user: User = self.http.json(Call::get("/user")).await?;
        Ok(Some(user.login))
    }

    pub(super) async fn user_exists(&self, login: &str) -> Result<bool> {
        let found = self
            .http
            .json::<Value>(Call::get(&format!("/users/{}", enc(login))))
            .await;
        Ok(optional(found)?.is_some())
    }

    pub(super) async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let repos: Vec<WireRepo> = if self.auth.is_app() {
            self.http
                .pages(
                    "/installation/repositories?per_page=100",
                    Some("repositories"),
                )
                .await?
        } else {
            self.http.pages("/user/repos?per_page=100", None).await?
        };
        Ok(repos.into_iter().map(WireRepo::into_repository).collect())
    }

    pub(super) async fn get_repository(&self, repo: &str) -> Result<Repository> {
        let wire: WireRepo = self.http.json(Call::get(&format!("/repos/{repo}"))).await?;
        Ok(wire.into_repository())
    }

    pub(super) async fn get_branch(&self, repo: &str, name: &str) -> Result<Option<Branch>> {
        let path = format!("/repos/{repo}/branches/{}", encode_path(name));
        let branch = optional(self.http.json::<WireBranch>(Call::get(&path)).await)?;
        Ok(branch.map(|b| Branch {
            name: name.to_owned(),
            sha: b.commit.sha,
        }))
    }

    pub(super) async fn is_branch_protected(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Option<bool>> {
        let path = format!("/repos/{repo}/branches/{}", encode_path(branch));
        let wire: WireBranch = self.http.json(Call::get(&path)).await?;
        Ok(Some(wire.protected))
    }

    pub(super) async fn required_checks(&self, repo: &str, branch: &str) -> Result<Vec<String>> {
        let rules_path = format!("/repos/{repo}/rules/branches/{}", encode_path(branch));
        let rules: Vec<Rule> = match self.http.json(Call::get(&rules_path)).await {
            Ok(rules) => rules,
            Err(ForgeError::Unauthorized {
                message,
                status: 403,
            }) if message.contains(RULES_NOT_IN_PLAN) => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let path = format!("/repos/{repo}/branches/{}", encode_path(branch));
        let protected: WireBranch = self.http.json(Call::get(&path)).await?;
        let ruled = rules
            .into_iter()
            .filter(|r| r.kind == "required_status_checks")
            .flat_map(|r| r.parameters.required_status_checks)
            .map(|c| c.context);
        let mut names: Vec<String> = Vec::new();
        for name in protected
            .protection
            .required_status_checks
            .contexts
            .into_iter()
            .chain(ruled)
        {
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }

    pub(super) async fn can_write(&self, repo: &str) -> Result<bool> {
        let wire: WireRepo = self.http.json(Call::get(&format!("/repos/{repo}"))).await?;
        Ok(wire.permissions.push)
    }

    pub(super) async fn file_exists(&self, repo: &str, path: &str, git_ref: &str) -> Result<bool> {
        let url = format!(
            "/repos/{repo}/contents/{}?ref={}",
            encode_path(path),
            enc(git_ref)
        );
        Ok(optional(self.http.send(Call::get(&url)).await)?.is_some())
    }

    pub(super) async fn count_issue_forms(&self, repo: &str, git_ref: &str) -> Result<u32> {
        let url = format!(
            "/repos/{repo}/contents/.github/ISSUE_TEMPLATE?ref={}",
            enc(git_ref)
        );
        let Some(entries) = optional(self.http.json::<Value>(Call::get(&url)).await)? else {
            return Ok(0);
        };
        let entries: Vec<Named> = serde_json::from_value(entries).unwrap_or_default();
        let forms = entries
            .iter()
            .filter(|f| f.kind == "file" && is_issue_form(&f.name))
            .count();
        Ok(u32::try_from(forms).unwrap_or(u32::MAX))
    }

    pub(super) async fn list_files(
        &self,
        repo: &str,
        git_ref: Option<&str>,
    ) -> Result<FileListing> {
        let target = match git_ref {
            Some(git_ref) => git_ref.to_owned(),
            None => self.get_repository(repo).await?.default_branch,
        };
        let commit: WireCommit = self
            .http
            .json(Call::get(&format!(
                "/repos/{repo}/commits/{}",
                enc(&target)
            )))
            .await?;
        let tree: Tree = self
            .http
            .json(Call::get(&format!(
                "/repos/{repo}/git/trees/{}?recursive=1",
                commit.commit.tree.sha
            )))
            .await?;
        Ok(FileListing {
            commit: commit.sha,
            paths: tree
                .tree
                .into_iter()
                .filter(|t| t.kind == "blob")
                .map(|t| t.path)
                .collect(),
            truncated: tree.truncated,
        })
    }

    pub(super) async fn get_file(
        &self,
        repo: &str,
        path: &str,
        git_ref: Option<&str>,
    ) -> Result<String> {
        let query = git_ref.map_or_else(String::new, |r| format!("?ref={}", enc(r)));
        let url = format!("/repos/{repo}/contents/{}{query}", encode_path(path));
        let file: WireFile = self.http.json(Call::get(&url)).await?;
        let data = if file.encoding == "base64" {
            file.content
        } else {
            let blob: WireFile = self
                .http
                .json(Call::get(&format!("/repos/{repo}/git/blobs/{}", file.sha)))
                .await?;
            blob.content
        };
        Ok(decode_content(&data))
    }

    pub(super) async fn get_commit_date(&self, repo: &str, sha: &str) -> Result<DateTime<Utc>> {
        let commit: WireCommit = self
            .http
            .json(Call::get(&format!("/repos/{repo}/commits/{sha}")))
            .await?;
        Ok(commit.commit.committer.date)
    }

    pub(super) async fn list_tags(&self, repo: &str) -> Result<Vec<String>> {
        let tags: Vec<Named> = self
            .http
            .pages(&format!("/repos/{repo}/tags?per_page=100"), None)
            .await?;
        Ok(tags.into_iter().map(|t| t.name).collect())
    }

    pub(super) async fn tag_sha(&self, repo: &str, tag: &str) -> Result<Option<String>> {
        let path = format!("/repos/{repo}/commits/{}", enc(tag));
        match self.http.json::<Sha>(Call::get(&path)).await {
            Ok(commit) => Ok(Some(commit.sha)),
            Err(ForgeError::NotFound { .. } | ForgeError::Rejected { status: 422, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn merge_into_branch(
        &self,
        repo: &str,
        branch: &str,
        head_sha: &str,
    ) -> Result<BranchMerge> {
        let short: String = head_sha.chars().take(7).collect();
        let call = Call::post(
            &format!("/repos/{repo}/merges"),
            json!({
                "base": branch,
                "head": head_sha,
                "commit_message": format!("bauherr train: merge {short}"),
            }),
        )
        .idempotent();
        match self.http.json::<Option<Sha>>(call).await {
            Ok(Some(merged)) => Ok(BranchMerge::Merged { sha: merged.sha }),
            Ok(None) => {
                let path = format!("/repos/{repo}/git/ref/heads/{}", encode_path(branch));
                let tip: RefObject = self.http.json(Call::get(&path)).await?;
                Ok(BranchMerge::Merged {
                    sha: tip.object.sha,
                })
            }
            Err(ForgeError::Rejected { status: 409, .. }) => Ok(BranchMerge::Conflict),
            Err(error) => Err(error),
        }
    }
}
