#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use bauherr_core::decisions::Person;
use bauherr_core::events::AppEvent;
use bauherr_core::lifecycle::Role;
use bauherr_forge::{ForgeRead, ForgeWrite};
use bauherr_server::engine::{Decision, Engine, EngineError, Outside, SubmitResult, Unwired};
use bauherr_server::forge_io::writer::MirrorStore;
use bauherr_server::runs::leases::{ClaimInput, Claimed, claim};
use bauherr_server::state::Merge;
use bauherr_server::store::events::{NewEvent, append_event};
use bauherr_server::store::records::{StoredCard, read_record};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::REPO;
use crate::writer_support::{Bench, pull_request};

pub const BUILDER: Role = Role::Builder;
pub const REVIEWER: Role = Role::Reviewer;
pub const VERIFIER: Role = Role::Verifier;

/// How the engine reaches the forge in a test.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wiring {
    /// No writer: nothing is written to a forge, merges go to the recording merge.
    Bare,
    /// The writer over the fake forge for effects, merges go to the recording merge.
    Writer,
    /// The writer over the fake forge for effects and merges.
    Merging,
}

/// One Workspace with an active Product on `REPO`, the fake forge with its Mirror, and the engine.
pub struct Rig {
    pub bench: Bench,
    pub engine: Engine,
}

pub struct View {
    pub stage: &'static str,
    pub waiting_on: &'static str,
    pub card: Option<StoredCard>,
    pub parked: Option<String>,
    pub types: Vec<&'static str>,
}

impl View {
    /// Stage, who it waits on, and the card as `kind:reason`.
    pub fn at(&self) -> (&'static str, &'static str, Option<String>) {
        let card = self
            .card
            .as_ref()
            .map(|card| format!("{}:{}", card.shown.card.as_str(), card.shown.reason));
        (self.stage, self.waiting_on, card)
    }

    pub fn count(&self, kind: &str) -> usize {
        self.types.iter().filter(|t| **t == kind).count()
    }

    pub fn options(&self) -> Vec<String> {
        self.card.as_ref().unwrap().shown.options.clone()
    }
}

/// The pull request of a patch: its number and head commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: i64,
    pub sha: String,
}

impl Rig {
    pub async fn new(pool: PgPool) -> Self {
        Self::with(pool, Wiring::Bare, Arc::new(Unwired)).await
    }

    pub async fn with(pool: PgPool, wiring: Wiring, outside: Arc<dyn Outside>) -> Self {
        Self::build(Bench::new(pool).await, wiring, outside, None)
    }

    /// `merge` replaces the merge the wiring names.
    pub fn build(
        bench: Bench,
        wiring: Wiring,
        outside: Arc<dyn Outside>,
        merge: Option<Arc<dyn Merge>>,
    ) -> Self {
        let mut state = bench.app.state.clone();
        if wiring == Wiring::Merging {
            state.merge = Arc::new(bench.writer.clone());
        }
        if let Some(merge) = merge {
            state.merge = merge;
        }
        let mirror =
            (wiring != Wiring::Bare).then(|| -> Arc<dyn MirrorStore> { bench.mirror.clone() });
        let engine = Engine::new(&state, mirror, outside);
        Self { bench, engine }
    }

    pub fn pool(&self) -> &PgPool {
        &self.bench.app.pool
    }

    pub fn owner(&self) -> Person {
        Person {
            id: self.bench.world.account.to_string(),
            role: "admin".to_owned(),
            workspace_ids: vec![self.bench.world.workspace],
            name: Some("Jo".to_owned()),
        }
    }

    /// A mirrored issue and its record, not advanced yet.
    pub async fn record(&self) -> i64 {
        self.bench.issues(&["list is empty"]).await;
        self.bench.sync().await;
        let number = self.bench.app.forge.issues(REPO).last().unwrap().number;
        self.bench.record(number).await.id
    }

    /// A record whose intake run is queued.
    pub async fn fresh(&self) -> i64 {
        let id = self.record().await;
        self.engine.advance(id).await.unwrap();
        id
    }

    pub async fn view(&self, id: i64) -> View {
        let stored = read_record(self.pool(), id).await.unwrap();
        let events = self.bench.events(id).await;
        View {
            stage: stored.stage.as_str(),
            waiting_on: stored.waiting_on.as_str(),
            card: stored.card,
            parked: stored.parked,
            types: events.iter().map(|event| event.kind().as_str()).collect(),
        }
    }

    pub async fn claim(&self, role: Role, by: &str) -> Claimed {
        let input = ClaimInput {
            workspace: self.bench.world.workspace,
            role,
            by,
            now: self.bench.app.state.clock.now(),
            executor: None,
            client_session: None,
        };
        claim(self.pool(), &input)
            .await
            .unwrap()
            .expect("a queued run")
    }

    pub async fn submit(
        &self,
        claimed: &Claimed,
        result: &Value,
    ) -> Result<SubmitResult, EngineError> {
        self.engine
            .submit(claimed.run.id, claimed.token.expose(), result)
            .await
    }

    /// Claims the queued run of `role` as `exec-<role>` and submits `result`.
    pub async fn work(&self, id: i64, role: Role, result: &Value) -> SubmitResult {
        let claimed = self.claim(role, &format!("exec-{}", role.as_str())).await;
        assert_eq!(claimed.run.record_id, id);
        self.submit(&claimed, result).await.unwrap()
    }

    pub async fn accepted(&self, id: i64, role: Role, result: &Value) {
        assert_eq!(self.work(id, role, result).await, SubmitResult::Accepted);
    }

    /// A branch with one commit and its pull request, mirrored.
    pub async fn pull(&self, branch: &str) -> Pull {
        let forge = &self.bench.app.forge;
        forge.create_branch(REPO, branch, None).unwrap();
        let new = pull_request("fix", "", branch);
        let number = forge.open_pull_request(REPO, new).await.unwrap().number;
        Pull {
            number,
            sha: self.push(branch).await,
        }
    }

    /// One more commit on the branch, mirrored: the new head.
    pub async fn push(&self, branch: &str) -> String {
        let forge = &self.bench.app.forge;
        let nth = forge.calls().len();
        let sha = forge
            .commit(REPO, branch, "a.txt", &format!("{branch}-{nth}"))
            .unwrap();
        self.mirror().await;
        sha
    }

    /// Copies the forge into the Mirror, every pull request with its current head.
    pub async fn mirror(&self) {
        let forge = &self.bench.app.forge;
        for pull in forge.pull_requests(REPO) {
            forge.get_pull_request(REPO, pull.number).await.unwrap();
        }
        self.bench.sync().await;
    }

    /// One passing proof per criterion c1 to c3: their ids.
    pub async fn proofs(&self, id: i64) -> Vec<String> {
        let mut ids = Vec::new();
        for criterion in ["c1", "c2", "c3"] {
            let proof: i64 = sqlx::query_scalar(
                "INSERT INTO proofs (workspace_id, record_id, criterion, kind, source, sha, body)
                 VALUES ($1, $2, $3, 'output', 'session', 'sha', 'ok') RETURNING id",
            )
            .bind(self.bench.world.workspace)
            .bind(id)
            .bind(criterion)
            .fetch_one(self.pool())
            .await
            .unwrap();
            ids.push(proof.to_string());
        }
        ids
    }

    /// Intake accepted and the Brief handed in; `open` leaves a decision for the owner.
    pub async fn to_brief(&self, open: bool) -> i64 {
        let id = self.fresh().await;
        self.accepted(id, BUILDER, &intake()).await;
        self.accepted(id, BUILDER, &brief(open)).await;
        id
    }

    /// Patch `p1` built on a new pull request: the review run is queued.
    pub async fn to_verify(&self) -> (i64, Pull) {
        let id = self.to_brief(false).await;
        let pull = self.pull("fix").await;
        self.accepted(id, BUILDER, &build(&pull, "p1")).await;
        (id, pull)
    }

    /// Reviews without findings, then hands in the verdict of `patch`.
    pub async fn verdict(&self, id: i64, pull: &Pull, patch: &str, pass: bool) -> SubmitResult {
        self.accepted(id, REVIEWER, &review(pull, patch)).await;
        let proofs = self.proofs(id).await;
        self.work(id, VERIFIER, &verify(pull, patch, &proofs, pass))
            .await
    }

    /// Verified and merged: the Result card is open.
    pub async fn to_result(&self) -> i64 {
        let (id, pull) = self.to_verify().await;
        let taken = self.verdict(id, &pull, "p1", true).await;
        assert_eq!(taken, SubmitResult::Accepted);
        id
    }

    pub async fn seq(&self, id: i64) -> u32 {
        let stored = read_record(self.pool(), id).await.unwrap();
        stored.card.map_or(0, |card| card.seq)
    }

    /// The owner's decision on the card shown now.
    pub async fn decide(&self, id: i64, decision: Decision) -> Result<(), EngineError> {
        let decision = Decision {
            seq: self.seq(id).await,
            ..decision
        };
        self.engine.decide(id, &self.owner(), &decision).await
    }

    pub async fn answer(&self, id: i64, ask: &str, choice: &str) -> Result<(), EngineError> {
        self.decide(id, choose(ask, choice)).await
    }

    /// Appends an event as the factory, as the Mirror would.
    pub async fn append(&self, id: i64, event: AppEvent) {
        let new = NewEvent {
            event,
            actor: bauherr_core::events::Actor::Factory,
            actor_id: None,
        };
        append_event(self.pool(), id, &new).await.unwrap();
    }

    pub async fn run_statuses(&self, id: i64) -> Vec<String> {
        sqlx::query_scalar("SELECT status FROM stage_runs WHERE record_id = $1 ORDER BY id")
            .bind(id)
            .fetch_all(self.pool())
            .await
            .unwrap()
    }

    pub async fn set_product(&self, sql: &'static str) {
        sqlx::query(sql)
            .bind(self.bench.world.product)
            .execute(self.pool())
            .await
            .unwrap();
    }
}

pub fn choose(ask: &str, choice: &str) -> Decision {
    Decision {
        ask: ask.to_owned(),
        choice: choice.to_owned(),
        ..Decision::default()
    }
}

pub fn intake() -> Value {
    json!({ "outcome": "accepted", "type": "bug", "reason": "clear" })
}

pub fn brief(open: bool) -> Value {
    let option = |id: &str| json!({ "id": id, "label": id.to_uppercase() });
    let decision = json!({ "question": "Which way?", "options": [option("a"), option("b")], "recommended": "a" });
    json!({
        "goal": "Show the rows in the list",
        "criteria": [
            { "text": "The list shows its rows", "verify": { "kind": "test", "how": "list test" } },
            { "text": "The list loads without an error", "verify": { "kind": "command", "how": "run the loader" } },
            { "text": "The page looks right", "verify": { "kind": "screenshot", "how": "open the page" } },
        ],
        "outOfScope": ["export"],
        "visible": false,
        "risk": { "door": "two-way", "areas": [], "rollback": "revert" },
        "decisions": if open { vec![decision] } else { Vec::new() },
        "plan": ["fix the query"],
        "shape": "- src/list.ts: query()\n+ src/list.ts: query(limit)",
    })
}

pub fn build(pull: &Pull, patch: &str) -> Value {
    let check = |criterion: &str| json!({ "criterion": criterion, "status": "met", "pointer": "src/list.ts" });
    json!({
        "pr": pull.number,
        "headSha": pull.sha,
        "patchId": patch,
        "selfCheck": [check("c1"), check("c2"), check("c3")],
        "handoff": "Open the list page and check the rows.",
        "addressed": [],
    })
}

pub fn review(pull: &Pull, patch: &str) -> Value {
    json!({ "patchId": patch, "headSha": pull.sha, "findings": [] })
}

/// A verdict on `patch`: all criteria met with their proofs, or `c1` missing and changes asked.
pub fn verify(pull: &Pull, patch: &str, proofs: &[String], pass: bool) -> Value {
    let met =
        |n: usize| json!({ "id": format!("c{}", n + 1), "status": "met", "proof": [proofs[n]] });
    let first = if pass {
        met(0)
    } else {
        json!({ "id": "c1", "status": "missing", "proof": [] })
    };
    json!({
        "headSha": pull.sha,
        "patchId": patch,
        "criteria": [first, met(1), met(2)],
        "findings": [],
        "verdict": if pass { "pass" } else { "changes" },
        "changes": [],
        "walkthrough": [],
        "notVerified": [],
    })
}

/// Waits until a statement in this database is blocked by a lock: the other side of a race has arrived.
pub async fn until_blocked(pool: &PgPool) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("no statement waits for a lock");
}

/// The sentence of a refusal with the name of its kind in front: `StaleDecision: The ticket ...`.
pub fn refusal<T: std::fmt::Debug>(result: Result<T, EngineError>) -> String {
    let error = result.unwrap_err();
    let debug = format!("{error:?}");
    let head = debug.split('"').next().unwrap().trim_end_matches('(');
    let kind = head.rsplit('(').next().unwrap();
    format!("{kind}: {error}")
}
