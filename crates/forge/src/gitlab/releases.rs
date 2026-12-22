use chrono::Duration;
use serde_json::{Value, json};

use super::Gitlab;
use super::wire::{enc, iso_millis, list, maybe_text, missing, release, text};
use crate::http::Call;
use crate::types::{
    DeployStart, Deployment, DeploymentState, ForgeError, NewRelease, Release, Result,
};

const UPCOMING_DAYS: i64 = 365;

fn deployment_state(status: &str) -> DeploymentState {
    match status {
        "success" => DeploymentState::Success,
        "failed" | "canceled" => DeploymentState::Failure,
        _ => DeploymentState::Pending,
    }
}

impl Gitlab {
    pub(super) async fn list_releases(&self, repo: &str) -> Result<Vec<Release>> {
        let releases = self
            .get(&format!("{}/releases?per_page=30", Self::project(repo)))
            .await?;
        Ok(list(&releases).iter().map(release).collect())
    }

    pub(super) async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<Option<Release>> {
        let path = format!("{}/releases/{}", Self::project(repo), enc(tag));
        Ok(missing(self.get(&path).await)?.map(|r| release(&r)))
    }

    /// GitLab has no draft: the release is created with a `released_at` a year ahead, which GitLab lists as upcoming.
    pub(super) async fn draft_release(&self, repo: &str, new: &NewRelease) -> Result<Release> {
        if let Some(known) = self.release_by_tag(repo, &new.tag).await? {
            return Ok(known);
        }
        let project = Self::project(repo);
        let tag = Call::post(
            &format!("{project}/repository/tags"),
            json!({ "tag_name": new.tag, "ref": new.sha }),
        );
        match self.http.json::<Value>(tag).await {
            Ok(_) | Err(ForgeError::Rejected { status: 400, .. }) => {}
            Err(e) => return Err(e),
        }
        let upcoming = (self.now)() + Duration::days(UPCOMING_DAYS);
        let created: Value = self
            .http
            .json(Call::post(
                &format!("{project}/releases"),
                json!({
                    "tag_name": new.tag,
                    "ref": new.sha,
                    "name": new.name,
                    "description": new.body,
                    "released_at": iso_millis(upcoming),
                }),
            ))
            .await?;
        Ok(Release {
            draft: true,
            ..release(&created)
        })
    }

    pub(super) async fn publish_release(
        &self,
        repo: &str,
        id: &str,
        body: &str,
    ) -> Result<Release> {
        let call = Call::put(
            &format!("{}/releases/{}", Self::project(repo), enc(id)),
            json!({ "description": body, "released_at": iso_millis((self.now)()) }),
        )
        .idempotent();
        Ok(release(&self.http.json::<Value>(call).await?))
    }

    pub(super) async fn start_deploy(&self, repo: &str, deploy: &DeployStart) -> Result<()> {
        let variables: Vec<Value> = deploy
            .inputs
            .iter()
            .map(|(key, value)| json!({ "key": key, "value": value }))
            .collect();
        let call = Call::post(
            &format!("{}/pipeline", Self::project(repo)),
            json!({ "ref": deploy.git_ref, "variables": variables }),
        );
        self.http.json::<Value>(call).await?;
        Ok(())
    }

    pub(super) async fn latest_deployment(
        &self,
        repo: &str,
        environment: &str,
    ) -> Result<Option<Deployment>> {
        let path = format!(
            "{}/deployments?environment={}&order_by=created_at&sort=desc&per_page=1",
            Self::project(repo),
            enc(environment)
        );
        let deployments = self.get(&path).await?;
        let Some(d) = list(&deployments).first() else {
            return Ok(None);
        };
        let deployed = text(&d["deployable"]["commit"]["id"]);
        let sha = if deployed.is_empty() {
            text(&d["sha"])
        } else {
            deployed
        };
        Ok(Some(Deployment {
            sha: sha.to_owned(),
            url: maybe_text(&d["environment"]["external_url"]).map(str::to_owned),
            state: deployment_state(text(&d["status"])),
        }))
    }
}
