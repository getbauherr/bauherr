#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bauherr_runner::{Lease, Server, Work};
use bauherr_server::engine::Unwired;
use bauherr_server::forge_io::connect::Connector;
use bauherr_server::runs::runner::{BoxError, Neighbours, Parts, RunnerServer};
use bauherr_server::secrets::encrypt;
use bauherr_server::store::runs::{Run, read_run};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::engine_support::{Rig, Wiring};

pub const GATEWAY_KEY: &str = "gw-key";
pub const GIT_TOKEN: &str = "pat-1";

/// The run tools as a script: the pack of every run, the comments that wait, and who got them.
#[derive(Default)]
pub struct Tools {
    pub skill: Mutex<Option<String>>,
    pub pack_error: Mutex<Option<String>>,
    pub comments: Mutex<Vec<Value>>,
    pub handed_to: Mutex<Vec<i64>>,
}

#[async_trait]
impl Neighbours for Tools {
    async fn pack(&self, run: &Run) -> Result<Value, BoxError> {
        if let Some(error) = self.pack_error.lock().unwrap().clone() {
            return Err(error.into());
        }
        Ok(json!({
            "runId": run.id,
            "stage": run.stage,
            "skill": *self.skill.lock().unwrap(),
            "resultSchema": {
                "type": "object",
                "properties": { "summary": {}, "pr": {}, "headSha": {}, "patchId": {} },
                "required": ["summary", "pr", "headSha", "patchId"],
            },
            "newComments": [],
        }))
    }

    async fn hand_over(&self, run: &Run) -> Result<Vec<Value>, BoxError> {
        self.handed_to.lock().unwrap().push(run.id);
        Ok(std::mem::take(&mut *self.comments.lock().unwrap()))
    }
}

fn parts_of(rig: &Rig, tools: &Arc<Tools>) -> Parts {
    let state = &rig.bench.app.state;
    Parts {
        engine: rig.engine.clone(),
        mirror: rig.bench.mirror.clone(),
        connector: Arc::new(Connector::new(state.pool.clone(), state.keys.clone())),
        neighbours: tools.clone(),
    }
}

/// The Runner server over the engine rig: the Product is worked by the Runner, the Workspace has its
/// gateway key and models, the Connection its token.
pub struct Desk {
    pub rig: Rig,
    pub server: RunnerServer,
    pub tools: Arc<Tools>,
}

impl Desk {
    pub async fn new(pool: PgPool) -> Self {
        let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
        let state = &rig.bench.app.state;
        let world = rig.bench.world;
        sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
            .bind(world.product)
            .execute(rig.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE workspaces SET gateway_key = $2, model_by_tier = $3 WHERE id = $1")
            .bind(world.workspace)
            .bind(encrypt(&state.keys, GATEWAY_KEY).unwrap())
            .bind(json!({ "cheap": "small", "standard": "std", "strong": "big" }))
            .execute(rig.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE connections SET secret = $2 WHERE id = $1")
            .bind(world.connection)
            .bind(encrypt(&state.keys, GIT_TOKEN).unwrap())
            .execute(rig.pool())
            .await
            .unwrap();
        let tools = Arc::new(Tools::default());
        let server = RunnerServer::new(state, parts_of(&rig, &tools));
        Self { rig, server, tools }
    }

    /// The parts `server` was built from, for a second server or the pool.
    pub fn parts(&self) -> Parts {
        parts_of(&self.rig, &self.tools)
    }

    pub fn pool(&self) -> &PgPool {
        self.rig.pool()
    }

    /// The next run of the Runner; panics when nothing was handed out.
    pub async fn claim(&self) -> Work {
        self.server.claim().await.unwrap().expect("a run to work")
    }

    pub async fn run(&self, lease: &Lease) -> Run {
        read_run(self.pool(), lease.run_id).await.unwrap()
    }

    /// The newest run of the record.
    pub async fn last_run(&self, record: i64) -> Run {
        let id: i64 = sqlx::query_scalar(
            "SELECT id FROM stage_runs WHERE record_id = $1 ORDER BY id DESC LIMIT 1",
        )
        .bind(record)
        .fetch_one(self.pool())
        .await
        .unwrap();
        read_run(self.pool(), id).await.unwrap()
    }

    pub async fn parked(&self, record: i64) -> Option<String> {
        sqlx::query_scalar("SELECT parked FROM records WHERE id = $1")
            .bind(record)
            .fetch_one(self.pool())
            .await
            .unwrap()
    }

    /// The branch `name` on the fake forge with one commit on it, as the Runner's push leaves it: its head.
    pub fn pushed(&self, name: &str) -> String {
        let forge = &self.rig.bench.app.forge;
        forge
            .create_branch(crate::common::REPO, name, None)
            .unwrap();
        forge
            .commit(crate::common::REPO, name, "change.txt", "x")
            .unwrap()
    }
}

pub fn wrong_token(lease: &Lease) -> Lease {
    Lease {
        run_id: lease.run_id,
        token: "not-the-token".to_owned(),
    }
}
