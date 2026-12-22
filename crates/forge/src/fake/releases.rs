use chrono::{DateTime, Utc};

use super::state::{State, not_found};
use crate::types::{DeployStart, NewRelease, Release, Result};

impl State {
    pub fn add_release(
        &mut self,
        repo: &str,
        draft: bool,
        new: NewRelease,
        created_at: Option<DateTime<Utc>>,
    ) -> Release {
        let (r, c, _) = self.split(repo);
        let release = Release {
            id: c.next_seq().to_string(),
            url: format!("https://fake/{repo}/releases/tag/{}", new.tag),
            tag: new.tag,
            sha: new.sha,
            body: new.body,
            created_at: Some(created_at.unwrap_or_else(Utc::now)),
            draft,
        };
        r.releases.push(release.clone());
        release
    }

    pub fn add_tag(&mut self, repo: &str, tag: &str, sha: Option<&str>) {
        let r = self.repo(repo);
        r.tags.push(tag.to_owned());
        if let Some(sha) = sha {
            r.tag_shas.insert(tag.to_owned(), sha.to_owned());
        }
    }

    pub fn list_tags(&mut self, repo: &str) -> Vec<String> {
        let r = self.repo(repo);
        r.releases
            .iter()
            .map(|x| x.tag.clone())
            .chain(r.tags.iter().cloned())
            .collect()
    }

    pub fn tag_sha(&mut self, repo: &str, tag: &str) -> Option<String> {
        let r = self.repo(repo);
        r.releases
            .iter()
            .find(|x| x.tag == tag)
            .map(|x| x.sha.clone())
            .or_else(|| r.tag_shas.get(tag).cloned())
    }

    pub fn list_releases(&mut self, repo: &str) -> Vec<Release> {
        let mut published: Vec<Release> = self
            .repo(repo)
            .releases
            .iter()
            .filter(|x| !x.draft)
            .cloned()
            .collect();
        published.reverse();
        published
    }

    pub fn release_by_tag(&mut self, repo: &str, tag: &str) -> Option<Release> {
        self.repo(repo)
            .releases
            .iter()
            .find(|x| !x.draft && x.tag == tag)
            .cloned()
    }

    pub fn draft_release(&mut self, repo: &str, new: NewRelease) -> Release {
        let r = self.repo(repo);
        if let Some(known) = r.releases.iter().find(|x| x.tag == new.tag) {
            return known.clone();
        }
        r.tags.retain(|t| *t != new.tag);
        let sha = r.tag_shas.get(&new.tag).cloned().unwrap_or(new.sha);
        self.add_release(repo, true, NewRelease { sha, ..new }, None)
    }

    pub fn publish_release(&mut self, repo: &str, id: &str, body: &str) -> Result<Release> {
        let release = self
            .repo(repo)
            .releases
            .iter_mut()
            .find(|x| x.id == id)
            .ok_or_else(|| not_found(format!("no release {id}")))?;
        release.draft = false;
        body.clone_into(&mut release.body);
        Ok(release.clone())
    }

    pub fn start_deploy(&mut self, repo: &str, deploy: DeployStart) {
        self.repo(repo).deploy_starts.push(deploy);
    }
}
