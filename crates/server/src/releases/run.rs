//! The release run: started by the owner, advanced step by step until it is done, waits or fails, and
//! answered by the owner when it failed.

use std::sync::Arc;

use bauherr_core::releases::forge_text::forge_text;
use bauherr_core::releases::run_steps::{
    ReleaseRun, RunOption, RunState, Step, StepStatus, is_published,
};
use bauherr_core::releases::version::valid_version;
use bauherr_core::text::markdown::inert_block;
use bauherr_core::views::iso::iso;
use sqlx::PgPool;

use super::notes_store::{NotesAt, UNRELEASED, read_notes, write_notes_for};
use super::ready::{ReleaseReady, ready_to_release};
use super::run_store::{
    NewRun, RunChange, abandon, claim, create_run, read_run, read_run_in, run_by_version,
    running_ids, save_run, unclaim,
};
use super::steps::{Outcome, Place, StepError};
use super::{ProductAt, ReleaseError};
use crate::clock::Clock;
use crate::forge_io::limits::hold_of_product;
use crate::forge_io::reader::reader_for;
use crate::forge_io::writer::ForgeWriter;
use crate::state::{AppState, Forges, Llm};

/// How long production may take to report the released build after the deploy was started.
pub const DEPLOY_LIMIT_MINUTES: i64 = 30;

/// Runs the releases of every Product. Cheap to clone.
#[derive(Clone)]
pub struct Releaser {
    pub(super) pool: PgPool,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) writer: ForgeWriter,
    pub(super) llm: Arc<dyn Llm>,
    forges: Arc<dyn Forges>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartInput {
    pub at: ProductAt,
    pub version: String,
    /// Where the notes of the Product are read in Bauherr; the forge release links to it.
    pub notes_link: String,
}

type Result<T> = std::result::Result<T, ReleaseError>;

fn refused<T>(sentence: impl Into<String>) -> Result<T> {
    Err(ReleaseError::Refused(sentence.into()))
}

fn checked(ready: Option<ReleaseReady>, version: &str) -> Result<ReleaseReady> {
    let Some(ready) = ready else {
        return refused("The repository has not been read yet.");
    };
    if let Some(refusal) = ready.refusal {
        return refused(refusal);
    }
    if !valid_version(version, &ready.tags) {
        return refused(format!(
            "{version} is already used or is not a version number such as v1.2.3."
        ));
    }
    Ok(ready)
}

impl Releaser {
    /// The releaser over the pool, clock, forges and model of `state`; `writer` makes its forge writes.
    pub fn new(state: &AppState, writer: ForgeWriter) -> Self {
        Self {
            pool: state.pool.clone(),
            clock: state.clock.clone(),
            forges: state.forges.clone(),
            llm: state.llm.clone(),
            writer,
        }
    }

    pub async fn ready(&self, at: ProductAt) -> sqlx::Result<Option<ReleaseReady>> {
        let mut conn = self.pool.acquire().await?;
        ready_to_release(&mut conn, at, self.clock.now()).await
    }

    async fn create(&self, input: &StartInput) -> Result<ReleaseRun> {
        let StartInput { at, version, .. } = input;
        if let Some(existing) = run_by_version(&self.pool, at.product, version).await?
            && existing.state != RunState::Abandoned
        {
            return Ok(existing);
        }
        let ready = checked(self.ready(*at).await?, version)?;
        let notes_at = NotesAt {
            workspace: at.workspace,
            product: at.product,
            version: UNRELEASED,
        };
        write_notes_for(&self.pool, self.llm.as_ref(), &notes_at, &ready.merged).await?;
        let notes = read_notes(&self.pool, at.product, UNRELEASED).await?;
        let (items, internal) =
            notes.map_or((Vec::new(), 0), |notes| (notes.items, notes.internal));
        let body = forge_text(
            &items,
            usize::try_from(internal).unwrap_or(0),
            &input.notes_link,
            &inert_block,
        );
        let new = NewRun {
            at: *at,
            version,
            sha: &ready.sha,
            body: &body,
            tickets: &ready.tickets,
        };
        create_run(&self.pool, &new).await
    }

    /// Starts the release of `version` and takes its first steps. A version that already has a run answers
    /// with that run, advanced once more. Returns the run as it stands afterwards.
    ///
    /// # Errors
    ///
    /// `Refused` with the sentence for the person when the Product cannot be released now or the version is
    /// taken or malformed.
    pub async fn start(&self, input: &StartInput) -> Result<Option<ReleaseRun>> {
        let run = self.create(input).await?;
        self.advance(run.id).await
    }

    pub(super) async fn persist(
        &self,
        run: &ReleaseRun,
        steps: &[Step],
        state: RunState,
        failure: Option<&str>,
    ) -> sqlx::Result<()> {
        let change = RunChange {
            steps,
            state,
            failure,
            forge_release: run.forge_release.as_deref(),
        };
        save_run(&self.pool, run.id, &change).await
    }

    async fn place_of(&self, run: &ReleaseRun) -> Result<Place> {
        let (repo, connection, kind): (String, i64, String) = sqlx::query_as(
            "SELECT s.repo, s.connection_id, c.kind FROM ticket_sources s \
             JOIN connections c ON c.id = s.connection_id \
             WHERE s.product_id = $1 AND s.workspace_id = $2 ORDER BY s.id LIMIT 1",
        )
        .bind(run.product)
        .bind(run.workspace)
        .fetch_one(&self.pool)
        .await?;
        let reads = reader_for(self.forges.as_ref(), connection).await?;
        Ok(Place { repo, kind, reads })
    }

    async fn advance_claimed(&self, mut run: ReleaseRun) -> Result<()> {
        let place = self.place_of(&run).await?;
        let mut steps = run.steps.clone();
        for index in 0..steps.len() {
            if steps[index].status == StepStatus::Done {
                continue;
            }
            let id = steps[index].id;
            match self.run_step(id, &mut run, &place, &mut steps).await {
                Ok(Outcome::Waiting) => {
                    return Ok(self.persist(&run, &steps, RunState::Running, None).await?);
                }
                Ok(Outcome::Done { link, detail }) => {
                    let step = &mut steps[index];
                    step.status = StepStatus::Done;
                    step.link = link;
                    step.detail = detail;
                    step.at = Some(iso(&self.clock.now()));
                    self.persist(&run, &steps, RunState::Running, None).await?;
                }
                Err(StepError::Observing(error)) => return Err(error.into()),
                Err(StepError::Failed(sentence)) => {
                    let step = &mut steps[index];
                    step.status = StepStatus::Failed;
                    step.detail = Some(sentence.clone());
                    let failed = self.persist(&run, &steps, RunState::Failed, Some(&sentence));
                    return Ok(failed.await?);
                }
            }
        }
        Ok(self.persist(&run, &steps, RunState::Done, None).await?)
    }

    /// Takes the open steps of a running run until one waits or fails. A run another worker holds, or one
    /// that is not running, is left alone. Returns the run as it stands afterwards.
    ///
    /// # Errors
    ///
    /// The Product only observes, its repository or forge client is gone, or the database failed. A step
    /// that fails is not an error: the run is failed and asks the owner.
    pub async fn advance(&self, id: i64) -> Result<Option<ReleaseRun>> {
        if claim(&self.pool, id, self.clock.now()).await? {
            let advanced = match read_run(&self.pool, id).await {
                Ok(Some(run)) if run.state == RunState::Running => self.advance_claimed(run).await,
                Ok(_) => Ok(()),
                Err(error) => Err(error.into()),
            };
            unclaim(&self.pool, id).await?;
            advanced?;
        }
        Ok(read_run(&self.pool, id).await?)
    }

    /// Advances every running run, oldest first, except those whose forge Connection is on hold. Returns
    /// how many were advanced. The first error ends the tick.
    pub async fn advance_running(&self) -> Result<usize> {
        let mut advanced = 0;
        for id in running_ids(&self.pool).await? {
            if let Some(run) = read_run(&self.pool, id).await? {
                let mut conn = self.pool.acquire().await?;
                let now = self.clock.now();
                let hold = hold_of_product(&mut conn, run.workspace, run.product, now).await?;
                if hold.is_some() {
                    continue;
                }
            }
            self.advance(id).await?;
            advanced += 1;
        }
        Ok(advanced)
    }

    /// The owner's answer to a failed run of the Product: check again, or give the version up and release a
    /// fixed one later. Giving up is ignored once the notes are published; any answer is ignored for a run
    /// that has not failed or belongs elsewhere.
    pub async fn answer(&self, at: ProductAt, id: i64, option: RunOption) -> Result<()> {
        let Some(run) = read_run_in(&self.pool, id, at)
            .await?
            .filter(|run| run.state == RunState::Failed)
        else {
            return Ok(());
        };
        if option == RunOption::ReleaseFixedLater {
            if !is_published(&run.steps) {
                abandon(&self.pool, id).await?;
            }
            return Ok(());
        }
        let steps: Vec<Step> = run
            .steps
            .iter()
            .cloned()
            .map(|step| match step.status {
                StepStatus::Failed => Step {
                    status: StepStatus::Todo,
                    detail: None,
                    ..step
                },
                _ => step,
            })
            .collect();
        self.persist(&run, &steps, RunState::Running, None).await?;
        self.advance(id).await?;
        Ok(())
    }
}
