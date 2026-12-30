//! The six steps of a release run. Each can run again after it stopped anywhere: what it already did on the
//! forge is found, not done twice.

use std::collections::BTreeMap;

use bauherr_core::releases::run_steps::{ReleaseRun, RunState, Step, StepId};
use bauherr_forge::{DeployStart, DeploymentState, ForgeError, NewRelease};
use chrono::{DateTime, TimeDelta};

use super::run::{DEPLOY_LIMIT_MINUTES, Releaser};
use super::run_store::drop_unreleased_notes;
use crate::forge_io::reader::ForgeReader;
use crate::forge_io::writer::{ProductTarget, Target, WriteError};
use crate::readiness::{FactsFilter, load_facts};

pub(super) enum Outcome {
    Done {
        link: Option<String>,
        detail: Option<String>,
    },
    /// Nothing to do yet: the next tick looks again.
    Waiting,
}

pub(super) enum StepError {
    /// The Product only observes: the run stays as it is.
    Observing(WriteError),
    /// The step failed; the sentence is what the owner reads.
    Failed(String),
}

impl From<WriteError> for StepError {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::ProductObserving(_) => Self::Observing(error),
            other => Self::Failed(other.to_string()),
        }
    }
}

impl From<ForgeError> for StepError {
    fn from(error: ForgeError) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<sqlx::Error> for StepError {
    fn from(error: sqlx::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

/// The repository a run releases, and the read view of its forge.
pub(super) struct Place {
    pub repo: String,
    pub kind: String,
    pub reads: ForgeReader,
}

type Stepped = Result<Outcome, StepError>;

fn done(link: Option<String>) -> Outcome {
    Outcome::Done { link, detail: None }
}

fn failed<T>(sentence: String) -> Result<T, StepError> {
    Err(StepError::Failed(sentence))
}

fn commit(run: &ReleaseRun) -> String {
    run.sha.chars().take(7).collect()
}

fn target(run: &ReleaseRun) -> ProductTarget {
    ProductTarget {
        workspace: run.workspace,
        product: run.product,
    }
}

fn pipelines_of(kind: &str, repo_url: &str) -> String {
    if kind == "gitlab" {
        format!("{repo_url}/-/pipelines")
    } else {
        format!("{repo_url}/actions")
    }
}

fn overdue(steps: &[Step], now: DateTime<chrono::Utc>) -> bool {
    steps
        .iter()
        .find(|step| step.id == StepId::Deploy)
        .and_then(|step| DateTime::parse_from_rfc3339(step.at.as_deref()?).ok())
        .is_some_and(|since| now - since.to_utc() >= TimeDelta::minutes(DEPLOY_LIMIT_MINUTES))
}

async fn check(run: &ReleaseRun, place: &Place) -> Stepped {
    let deployment = place
        .reads
        .latest_deployment(&place.repo, "production")
        .await?;
    let Some(url) = deployment
        .and_then(|found| found.url)
        .filter(|url| !url.is_empty())
    else {
        return failed("Production reports no address to check.".to_owned());
    };
    if !place
        .reads
        .commit_endpoint(&place.repo, &url, &run.sha)
        .await?
    {
        return failed(format!("Production does not show commit {}.", commit(run)));
    }
    Ok(done(Some(url)))
}

impl Releaser {
    async fn tag(&self, run: &mut ReleaseRun) -> Stepped {
        let new = NewRelease {
            tag: run.version.clone(),
            sha: run.sha.clone(),
            name: run.version.clone(),
            body: run.body.clone(),
        };
        let release = self.writer.draft_release(target(run), new).await?;
        if release.sha != run.sha {
            return failed(format!(
                "{} already exists on another commit than {}.",
                run.version,
                commit(run)
            ));
        }
        run.forge_release = Some(release.id);
        Ok(done(Some(release.url)))
    }

    async fn start_production(&self, run: &ReleaseRun) -> Result<(), StepError> {
        let filter = FactsFilter {
            workspace: run.workspace,
            product: run.product,
            now: self.clock.now(),
        };
        let loaded = load_facts(&mut *self.pool.acquire().await?, &filter).await?;
        let facts = loaded.and_then(|loaded| loaded.facts.release);
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let (Some(workflow), Some(input)) = facts.map_or((None, None), |facts| {
            (
                filled(facts.production_workflow),
                filled(facts.version_input),
            )
        }) else {
            return failed(
                "The production workflow or its version input is not known. Read the repository again."
                    .to_owned(),
            );
        };
        let deploy = DeployStart {
            workflow,
            git_ref: run.version.clone(),
            inputs: BTreeMap::from([(input, run.version.clone())]),
        };
        Ok(self.writer.start_deploy(target(run), deploy).await?)
    }

    async fn deploy(&self, run: &ReleaseRun, place: &Place, steps: &mut [Step]) -> Stepped {
        let started = steps
            .iter()
            .any(|step| step.id == StepId::Deploy && step.started == Some(true));
        let current = place
            .reads
            .latest_deployment(&place.repo, "production")
            .await?;
        let seen = current
            .is_some_and(|found| found.sha == run.sha && found.state != DeploymentState::Failure);
        if !seen && !started {
            self.start_production(run).await?;
            if let Some(mine) = steps.iter_mut().find(|step| step.id == StepId::Deploy) {
                mine.started = Some(true);
            }
            self.persist(run, steps, RunState::Running, None).await?;
        }
        let url = place.reads.get_repository(&place.repo).await?.url;
        Ok(done(Some(pipelines_of(&place.kind, &url))))
    }

    async fn wait(&self, run: &ReleaseRun, place: &Place, steps: &[Step]) -> Stepped {
        let deployment = place
            .reads
            .latest_deployment(&place.repo, "production")
            .await?;
        match deployment.filter(|found| found.sha == run.sha) {
            Some(ours) if ours.state == DeploymentState::Failure => {
                return failed("The production deploy failed.".to_owned());
            }
            Some(ours) if ours.state == DeploymentState::Success => return Ok(done(ours.url)),
            _ => {}
        }
        if overdue(steps, self.clock.now()) {
            return failed(format!(
                "Production did not report {} within {DEPLOY_LIMIT_MINUTES} minutes.",
                commit(run)
            ));
        }
        Ok(Outcome::Waiting)
    }

    async fn publish(&self, run: &ReleaseRun) -> Stepped {
        let id = run.forge_release.as_deref().unwrap_or(&run.version);
        let release = self
            .writer
            .publish_release(target(run), id, &run.body)
            .await?;
        Ok(done(Some(release.url)))
    }

    async fn issue_item(
        &self,
        run: &ReleaseRun,
        repo: &str,
        number: i64,
    ) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3 AND kind = 'issue'",
        )
        .bind(run.workspace)
        .bind(repo)
        .bind(number)
        .fetch_optional(&self.pool)
        .await
    }

    async fn tell(&self, run: &ReleaseRun, place: &Place) -> Stepped {
        for ticket in &run.tickets {
            let Some(item_id) = self.issue_item(run, &place.repo, ticket.number).await? else {
                continue;
            };
            let target = Target {
                record_id: ticket.record_id,
                item_id,
            };
            let key = format!("released-{}", run.version);
            let body = format!("Released in {}.", run.version);
            self.writer.comment_on_ticket(target, &key, &body).await?;
        }
        drop_unreleased_notes(&self.pool, run.product).await?;
        Ok(Outcome::Done {
            link: None,
            detail: Some(format!("{} tickets", run.tickets.len())),
        })
    }

    pub(super) async fn run_step(
        &self,
        id: StepId,
        run: &mut ReleaseRun,
        place: &Place,
        steps: &mut [Step],
    ) -> Stepped {
        match id {
            StepId::Tag => self.tag(run).await,
            StepId::Deploy => self.deploy(run, place, steps).await,
            StepId::Wait => self.wait(run, place, steps).await,
            StepId::Check => check(run, place).await,
            StepId::Publish => self.publish(run).await,
            StepId::Tell => self.tell(run, place).await,
        }
    }
}
