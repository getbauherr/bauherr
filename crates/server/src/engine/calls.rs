use std::sync::Arc;

use bauherr_core::decisions::Person;
use bauherr_core::stages::Effect;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::Semaphore;

use super::{AgentQuestion, Core, Decision, EngineError, Outside, Result, SubmitResult};
use crate::clock::Clock;
use crate::forge_io::writer::{MirrorStore, writer_for};
use crate::runs::leases::Expired;
use crate::state::{AppState, Forges, Merge};

/// The one writer of lifecycle events. Cheap to clone. Every call runs to its end on its own task: a caller
/// that stops waiting does not cut it off between a forge write and the event that records it.
#[derive(Clone)]
pub struct Engine {
    pub(super) core: Arc<Core>,
}

fn slots(pool_max: u32) -> usize {
    usize::try_from(pool_max.saturating_sub(1) / 2)
        .unwrap_or(1)
        .max(1)
}

impl Engine {
    /// The engine over the pool, clock, forges and merge of `state`. Without `mirror` nothing is written to
    /// a forge. A call that works on a record holds at most two pool connections, and so many calls work at
    /// once that one connection stays free; the others wait without one.
    pub fn new(
        state: &AppState,
        mirror: Option<Arc<dyn MirrorStore>>,
        outside: Arc<dyn Outside>,
    ) -> Self {
        Self::over(
            state.pool.clone(),
            state.clock.clone(),
            state.forges.clone(),
            state.merge.clone(),
            mirror,
            outside,
        )
    }

    /// `new` from the parts of a state that is still being built.
    pub(crate) fn over(
        pool: PgPool,
        clock: Arc<dyn Clock>,
        forges: Arc<dyn Forges>,
        merge: Arc<dyn Merge>,
        mirror: Option<Arc<dyn MirrorStore>>,
        outside: Arc<dyn Outside>,
    ) -> Self {
        let slots = Semaphore::new(slots(pool.options().get_max_connections()));
        let forge = mirror.map(|mirror| writer_for(pool.clone(), forges, clock.clone(), mirror));
        let core = Core {
            pool,
            clock,
            merge,
            forge,
            outside,
            slots,
        };
        Self {
            core: Arc::new(core),
        }
    }

    async fn detached<T, F>(&self, call: impl FnOnce(Arc<Core>) -> F) -> Result<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let done = tokio::spawn(call(self.core.clone())).await;
        done.unwrap_or_else(|error| {
            Err(EngineError::Interrupted(format!(
                "The engine call did not finish: {error}."
            )))
        })
    }

    /// Takes the next steps of the record until it waits for someone, at most `MAX_ADVANCE_STEPS`. One
    /// advance works on a record at a time; a second one waits and starts from what the first left. When the
    /// record ends merged or closed, the Tickets it blocked, the ones stacked on it and its epics advance too.
    pub async fn advance(&self, record_id: i64) -> Result<()> {
        self.detached(|core| async move { core.advance(record_id).await })
            .await
    }

    /// Takes the owner's decision on the card the Ticket shows, then advances it and tells the forge what
    /// follows. A decision on another card than the one shown is refused as stale.
    pub async fn decide(&self, record_id: i64, person: &Person, decision: &Decision) -> Result<()> {
        let (person, decision) = (person.clone(), decision.clone());
        self.detached(|core| async move { core.decide(record_id, &person, &decision).await })
            .await
    }

    /// Takes the result of a claimed run: read, checked, gated, written to the record, then the Ticket
    /// advances. A first refusal leaves the run claimed for one corrected result, the second fails it.
    pub async fn submit(&self, run_id: i64, token: &str, raw: &Value) -> Result<SubmitResult> {
        let (token, raw) = (token.to_owned(), raw.clone());
        self.detached(|core| async move { core.submit(run_id, &token, &raw).await })
            .await
    }

    /// The agent gives its run back; with `need` the Ticket parks on what the agent is missing and asks the
    /// owner.
    pub async fn release_run(&self, run_id: i64, token: &str, need: Option<&str>) -> Result<()> {
        let (token, need) = (token.to_owned(), need.map(str::to_owned));
        self.detached(|core| async move { core.release_run(run_id, &token, need.as_deref()).await })
            .await
    }

    /// The agent's run failed for `reason`, cut to 300 characters.
    pub async fn fail_run(&self, run_id: i64, token: &str, reason: &str) -> Result<()> {
        let (token, reason) = (token.to_owned(), reason.to_owned());
        self.detached(|core| async move { core.fail_run(run_id, &token, &reason).await })
            .await
    }

    /// Ends every run whose lease ran out and logs `run.expired` for each in one transaction, then advances
    /// each record once. An advance that fails does not keep the other records from theirs: the first such
    /// error is returned after all of them.
    pub async fn expire_runs(&self) -> Result<Vec<Expired>> {
        self.detached(|core| async move { core.expire_runs().await })
            .await
    }

    /// The agent gives its run back and asks the owner; the Ticket shows the question as a card.
    pub async fn ask_owner(&self, run_id: i64, token: &str, question: AgentQuestion) -> Result<()> {
        let token = token.to_owned();
        self.detached(|core| async move { core.ask_owner(run_id, &token, question).await })
            .await
    }

    /// The agent gives its run back because it lacks `need`; the owner resumes or discards.
    pub async fn park_on_need(&self, run_id: i64, token: &str, need: &str) -> Result<()> {
        let (token, need) = (token.to_owned(), need.to_owned());
        self.detached(|core| async move { core.park_on_need(run_id, &token, &need).await })
            .await
    }

    /// The owner ends the live run; the Ticket asks how to go on.
    pub async fn stop_run(&self, record_id: i64, person: &Person) -> Result<()> {
        let person = person.clone();
        self.detached(|core| async move { core.stop_run(record_id, &person).await })
            .await
    }

    /// The owner ends the live run and the Ticket queues a fresh one.
    pub async fn restart_run(&self, record_id: i64, person: &Person) -> Result<()> {
        let person = person.clone();
        self.detached(|core| async move { core.restart_run(record_id, &person).await })
            .await
    }

    /// The owner puts an open Ticket before Ship away; the issue closes as not planned.
    pub async fn archive(&self, record_id: i64, person: &Person, note: Option<&str>) -> Result<()> {
        let (person, note) = (person.clone(), note.map(str::to_owned));
        self.detached(|core| async move { core.archive(record_id, &person, note.as_deref()).await })
            .await
    }

    /// The owner throws an open Ticket before Ship away; the issue closes as not planned.
    pub async fn discard(&self, record_id: i64, person: &Person, note: Option<&str>) -> Result<()> {
        let (person, note) = (person.clone(), note.map(str::to_owned));
        self.detached(|core| async move { core.discard(record_id, &person, note.as_deref()).await })
            .await
    }

    /// The owner takes an archived or forge-closed Ticket up again; the issue reopens first.
    pub async fn restore(&self, record_id: i64, person: &Person) -> Result<()> {
        let person = person.clone();
        self.detached(|core| async move { core.restore(record_id, &person).await })
            .await
    }

    /// Sends what a Product deferred while it only observed, once it is active: the kept questions, reviews
    /// and closes, then a step for every live Ticket, then the status comment of every Ticket whose Brief
    /// was approved.
    pub async fn send_deferred(&self, product: i64) -> Result<()> {
        self.detached(|core| async move { core.send_deferred(product).await })
            .await
    }

    /// Sends the writes that waited for a Connection on hold, where no hold is in force any more.
    pub async fn send_held(&self) -> Result<()> {
        self.detached(|core| async move { core.send_held().await })
            .await
    }

    /// Writes the effects to the forge, one after the other. A write that cannot go out now is kept as a
    /// deferred event for `send_deferred` or `send_held`; a forge failure never fails the caller. Without a
    /// forge writer, and for a Ticket whose issue is not mirrored, nothing happens.
    pub async fn run_effects(&self, record_id: i64, effects: &[Effect]) -> Result<()> {
        let effects = effects.to_vec();
        self.detached(|core| async move { core.run_effects(record_id, &effects).await })
            .await
    }
}
