use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::wire::{enc, list, missing, num, parse_time, repository, text};
use super::{Gitlab, unexpected};
use crate::http::Call;
use crate::types::{Branch, FileListing, ForgeError, Repository, Result};

const DEVELOPER: i64 = 30;
const ISSUE_TEMPLATES: &str = ".gitlab/issue_templates";

impl Gitlab {
    pub(super) async fn whoami(&self) -> Result<Option<String>> {
        let user = self.get("/user").await?;
        Ok(user["username"].as_str().map(str::to_owned))
    }

    pub(super) async fn user_exists(&self, login: &str) -> Result<bool> {
        let users = self.get(&format!("/users?username={}", enc(login))).await?;
        Ok(list(&users).first().is_some_and(|u| u["id"].is_number()))
    }

    pub(super) async fn list_repositories(&self) -> Result<Vec<Repository>> {
        let all = self.pages("/projects?membership=true&per_page=100").await?;
        Ok(all.iter().map(repository).collect())
    }

    pub(super) async fn get_repository(&self, repo: &str) -> Result<Repository> {
        Ok(repository(&self.get(&Self::project(repo)).await?))
    }

    pub(super) async fn get_branch(&self, repo: &str, name: &str) -> Result<Option<Branch>> {
        let path = format!("{}/repository/branches/{}", Self::project(repo), enc(name));
        Ok(missing(self.get(&path).await)?.map(|b| Branch {
            name: name.to_owned(),
            sha: text(&b["commit"]["id"]).to_owned(),
        }))
    }

    pub(super) async fn create_branch(&self, repo: &str, name: &str, from: &str) -> Result<()> {
        let path = format!(
            "{}/repository/branches?branch={}&ref={}",
            Self::project(repo),
            enc(name),
            enc(from)
        );
        self.http
            .json::<Value>(Call::post(&path, json!({})))
            .await?;
        Ok(())
    }

    /// A branch that is already gone is no error.
    pub(super) async fn delete_branch(&self, repo: &str, name: &str) -> Result<()> {
        let path = format!("{}/repository/branches/{}", Self::project(repo), enc(name));
        missing(
            self.http
                .json::<Value>(Call::delete(&path).idempotent())
                .await,
        )?;
        Ok(())
    }

    pub(super) async fn is_branch_protected(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Option<bool>> {
        let path = format!("{}/protected_branches/{}", Self::project(repo), enc(branch));
        match self.get(&path).await {
            Ok(_) => Ok(Some(true)),
            Err(ForgeError::NotFound { .. }) => Ok(Some(false)),
            Err(ForgeError::Unauthorized { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Whether `base` is contained in `head`.
    pub(super) async fn is_ancestor(&self, repo: &str, base: &str, head: &str) -> Result<bool> {
        let project = Self::project(repo);
        let commit = self
            .get(&format!("{project}/repository/commits/{}", enc(base)))
            .await?;
        let merge_base = self
            .get(&format!(
                "{project}/repository/merge_base?refs[]={}&refs[]={}",
                enc(base),
                enc(head)
            ))
            .await?;
        Ok(text(&merge_base["id"]) == text(&commit["id"]))
    }

    pub(super) async fn get_commit_date(&self, repo: &str, sha: &str) -> Result<DateTime<Utc>> {
        let path = format!("{}/repository/commits/{}", Self::project(repo), enc(sha));
        let commit = self.get(&path).await?;
        parse_time(text(&commit["committed_date"])).ok_or_else(|| {
            unexpected(format!(
                "GitLab GET {path}: the commit has no readable date"
            ))
        })
    }

    pub(super) async fn can_write(&self, repo: &str) -> Result<bool> {
        let project = self.get(&Self::project(repo)).await?;
        let level = |key: &str| num(&project["permissions"][key]["access_level"]);
        Ok(level("project_access").max(level("group_access")) >= DEVELOPER)
    }

    async fn file(&self, repo: &str, path: &str, git_ref: &str) -> Result<Value> {
        self.get(&format!(
            "{}/repository/files/{}?ref={}",
            Self::project(repo),
            enc(path),
            enc(git_ref)
        ))
        .await
    }

    async fn ref_or_default(&self, repo: &str, git_ref: Option<&str>) -> Result<String> {
        match git_ref {
            Some(r) => Ok(r.to_owned()),
            None => Ok(self.get_repository(repo).await?.default_branch),
        }
    }

    pub(super) async fn file_exists(&self, repo: &str, path: &str, git_ref: &str) -> Result<bool> {
        Ok(missing(self.file(repo, path, git_ref).await)?.is_some())
    }

    pub(super) async fn count_issue_forms(&self, repo: &str, git_ref: &str) -> Result<u32> {
        let path = format!(
            "{}/repository/tree?path={}&ref={}",
            Self::project(repo),
            enc(ISSUE_TEMPLATES),
            enc(git_ref)
        );
        let Some(entries) = missing(self.get(&path).await)? else {
            return Ok(0);
        };
        let count = list(&entries)
            .iter()
            .filter(|f| {
                text(&f["type"]) == "blob" && text(&f["name"]).strip_suffix(".md").is_some()
            })
            .count();
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    pub(super) async fn list_files(
        &self,
        repo: &str,
        git_ref: Option<&str>,
    ) -> Result<FileListing> {
        let project = Self::project(repo);
        let git_ref = self.ref_or_default(repo, git_ref).await?;
        let commit = self
            .get(&format!("{project}/repository/commits/{}", enc(&git_ref)))
            .await?;
        let id = text(&commit["id"]).to_owned();
        let tree = self
            .pages(&format!(
                "{project}/repository/tree?ref={}&recursive=true&per_page=100",
                enc(&id)
            ))
            .await?;
        Ok(FileListing {
            commit: id,
            paths: tree
                .iter()
                .filter(|t| text(&t["type"]) == "blob")
                .map(|t| text(&t["path"]).to_owned())
                .collect(),
            truncated: false,
        })
    }

    pub(super) async fn get_file(
        &self,
        repo: &str,
        path: &str,
        git_ref: Option<&str>,
    ) -> Result<String> {
        let git_ref = self.ref_or_default(repo, git_ref).await?;
        let file = self.file(repo, path, &git_ref).await?;
        let encoded: String = text(&file["content"])
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let bytes = STANDARD.decode(encoded).map_err(|e| {
            unexpected(format!(
                "GitLab GET {path}: the file is not valid base64: {e}"
            ))
        })?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) async fn list_tags(&self, repo: &str) -> Result<Vec<String>> {
        let tags = self
            .pages(&format!(
                "{}/repository/tags?per_page=100",
                Self::project(repo)
            ))
            .await?;
        Ok(tags.iter().map(|t| text(&t["name"]).to_owned()).collect())
    }

    pub(super) async fn tag_sha(&self, repo: &str, tag: &str) -> Result<Option<String>> {
        let path = format!("{}/repository/tags/{}", Self::project(repo), enc(tag));
        Ok(missing(self.get(&path).await)?.map(|t| text(&t["commit"]["id"]).to_owned()))
    }
}
