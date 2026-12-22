use serde_json::json;

use super::wire::{DeploymentStatus, WireCommit, WireDeployment, WireRelease, enc};
use super::{Github, optional};
use crate::http::Call;
use crate::types::{DeployStart, Deployment, ForgeError, NewRelease, Release, Result};

impl Github {
    async fn release_of(&self, repo: &str, release: WireRelease) -> Result<Option<Release>> {
        let path = format!("/repos/{repo}/commits/{}", enc(&release.tag_name));
        let commit = optional(self.http.json::<WireCommit>(Call::get(&path)).await)?;
        Ok(commit.map(|c| release.into_release(c.sha)))
    }

    pub(super) async fn list_releases(&self, repo: &str) -> Result<Vec<Release>> {
        let releases: Vec<WireRelease> = self
            .http
            .json(Call::get(&format!("/repos/{repo}/releases?per_page=30")))
            .await?;
        let mut out = Vec::new();
        for release in releases.into_iter().filter(|r| !r.draft) {
            out.extend(self.release_of(repo, release).await?);
        }
        Ok(out)
    }

    pub(super) async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<Option<Release>> {
        let path = format!("/repos/{repo}/releases/tags/{}", enc(tag));
        match optional(self.http.json::<WireRelease>(Call::get(&path)).await)? {
            Some(release) if !release.draft => self.release_of(repo, release).await,
            _ => Ok(None),
        }
    }

    async fn create_draft(&self, repo: &str, release: &NewRelease) -> Result<WireRelease> {
        let tag_ref = Call::post(
            &format!("/repos/{repo}/git/refs"),
            json!({"ref": format!("refs/tags/{}", release.tag), "sha": release.sha}),
        );
        match self.http.send(tag_ref).await {
            Ok(_) | Err(ForgeError::Rejected { status: 422, .. }) => {}
            Err(error) => return Err(error),
        }
        self.http
            .json(Call::post(
                &format!("/repos/{repo}/releases"),
                json!({
                    "tag_name": release.tag,
                    "target_commitish": release.sha,
                    "name": release.name,
                    "body": release.body,
                    "draft": true,
                }),
            ))
            .await
    }

    pub(super) async fn draft_release(&self, repo: &str, release: NewRelease) -> Result<Release> {
        let known: Vec<WireRelease> = self
            .http
            .json(Call::get(&format!("/repos/{repo}/releases?per_page=100")))
            .await?;
        let found = match known.into_iter().find(|r| r.tag_name == release.tag) {
            Some(found) => found,
            None => self.create_draft(repo, &release).await?,
        };
        let sha = self
            .tag_sha(repo, &release.tag)
            .await?
            .unwrap_or(release.sha);
        Ok(found.into_release(sha))
    }

    pub(super) async fn publish_release(
        &self,
        repo: &str,
        id: &str,
        body: &str,
    ) -> Result<Release> {
        let published: WireRelease = self
            .http
            .json(
                Call::patch(
                    &format!("/repos/{repo}/releases/{id}"),
                    json!({"draft": false, "body": body, "make_latest": "true"}),
                )
                .idempotent(),
            )
            .await?;
        let tag = published.tag_name.clone();
        self.release_of(repo, published)
            .await?
            .ok_or_else(|| ForgeError::Unexpected {
                message: format!("GitHub release {id}: its tag {tag} is gone"),
            })
    }

    pub(super) async fn start_deploy(&self, repo: &str, deploy: DeployStart) -> Result<()> {
        let file = deploy
            .workflow
            .rsplit('/')
            .next()
            .unwrap_or(&deploy.workflow);
        self.http
            .send(Call::post(
                &format!("/repos/{repo}/actions/workflows/{}/dispatches", enc(file)),
                json!({"ref": deploy.git_ref, "inputs": deploy.inputs}),
            ))
            .await?;
        Ok(())
    }

    pub(super) async fn latest_deployment(
        &self,
        repo: &str,
        environment: &str,
    ) -> Result<Option<Deployment>> {
        let deployments: Vec<WireDeployment> = self
            .http
            .json(Call::get(&format!(
                "/repos/{repo}/deployments?environment={}&per_page=1",
                enc(environment)
            )))
            .await?;
        let Some(deployment) = deployments.into_iter().next() else {
            return Ok(None);
        };
        let statuses: Vec<DeploymentStatus> = self
            .http
            .json(Call::get(&format!(
                "/repos/{repo}/deployments/{}/statuses?per_page=1",
                deployment.id
            )))
            .await?;
        Ok(Some(
            deployment.into_deployment(statuses.into_iter().next()),
        ))
    }
}
