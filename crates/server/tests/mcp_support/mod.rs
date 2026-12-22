#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use bauherr_server::auth::{accounts, keys};
use bauherr_server::engine::Unwired;
use bauherr_server::forge_io::writer::test_writer;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::common::{TestApp, World};
use crate::engine_support::{Rig, Wiring};
use crate::writer_support::{Bench, TestMirror};

pub const ACCEPTS: &str = "application/json, text/event-stream";

/// A `POST /mcp` the way an MCP client sends it; `key` is the bearer token.
pub fn post(key: &str, body: impl Into<String>) -> Request<Body> {
    Request::post("/mcp")
        .header(AUTHORIZATION, format!("Bearer {key}"))
        .header(ACCEPT, ACCEPTS)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body.into()))
        .unwrap()
}

pub fn rpc(method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
}

pub async fn agent_key(app: &TestApp, account: i64, workspace: i64) -> String {
    let owner = accounts::find(&app.pool, account).await.unwrap().unwrap();
    keys::mint_agent_key(&app.pool, &owner, "test", workspace, app.state.clock.now())
        .await
        .unwrap()
}

pub async fn personal_key(app: &TestApp, account: i64) -> String {
    keys::rotate_api_key(&app.pool, account, app.state.clock.now())
        .await
        .unwrap()
}

/// Calls a tool with `key`: its answer, or the sentence of its refusal.
pub async fn call(app: &TestApp, key: &str, name: &str, arguments: Value) -> Result<Value, String> {
    let params = json!({ "name": name, "arguments": arguments });
    let reply = app.send(post(key, rpc("tools/call", &params))).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let result = &reply.json()["result"];
    let text = result["content"][0]["text"].as_str().unwrap();
    if result["isError"] == json!(true) {
        Err(text.to_owned())
    } else {
        Ok(serde_json::from_str(text).unwrap())
    }
}

/// A claimed run as `next_work` handed it out.
pub struct Work {
    pub run: i64,
    pub token: String,
    pub context: Value,
}

impl Work {
    /// `runId` and `leaseToken` with the fields of `more`.
    pub fn with(&self, more: Value) -> Value {
        let mut fields = Map::new();
        fields.insert("runId".to_owned(), json!(self.run));
        fields.insert("leaseToken".to_owned(), json!(self.token));
        if let Value::Object(more) = more {
            fields.extend(more);
        }
        Value::Object(fields)
    }

    pub fn lease(&self) -> Value {
        self.with(json!({}))
    }
}

/// The engine rig behind the HTTP endpoint, with an agent key of its Workspace and the personal key of
/// its Admin.
pub struct Mcp {
    pub rig: Rig,
    pub agent: String,
    pub owner: String,
}

impl Mcp {
    pub async fn new(pool: PgPool) -> Self {
        Self::with_flags(pool, &[]).await
    }

    /// `flags` are command line settings of `Config`.
    pub async fn with_flags(pool: PgPool, flags: &[&str]) -> Self {
        let app = TestApp::with_flags(pool, flags);
        let world = World::seed(&app.pool, "alpha").await;
        let mirror = Arc::new(TestMirror(app.pool.clone()));
        let bench = Bench {
            writer: test_writer(&app.state, mirror.clone()),
            app,
            world,
            mirror,
        };
        let rig = Rig::build(bench, Wiring::Bare, Arc::new(Unwired), None);
        let (app, world) = (&rig.bench.app, rig.bench.world);
        Self {
            agent: agent_key(app, world.account, world.workspace).await,
            owner: personal_key(app, world.account).await,
            rig,
        }
    }

    pub fn app(&self) -> &TestApp {
        &self.rig.bench.app
    }

    pub fn pool(&self) -> &PgPool {
        &self.rig.bench.app.pool
    }

    pub fn world(&self) -> World {
        self.rig.bench.world
    }

    /// The answer of an agent tool.
    pub async fn ok(&self, name: &str, arguments: Value) -> Value {
        call(self.app(), &self.agent, name, arguments)
            .await
            .unwrap()
    }

    /// The sentence an agent tool refuses with.
    pub async fn refused(&self, name: &str, arguments: Value) -> String {
        call(self.app(), &self.agent, name, arguments)
            .await
            .unwrap_err()
    }

    pub async fn decide(&self, arguments: Value) -> Result<Value, String> {
        call(self.app(), &self.owner, "decide", arguments).await
    }

    /// Connects a session for `role` with `more` fields and returns its id.
    pub async fn session(&self, role: &str, more: Value) -> String {
        let mut fields = json!({ "role": role, "clientSession": "test-session-1" });
        if let (Some(fields), Value::Object(more)) = (fields.as_object_mut(), more) {
            fields.extend(more);
        }
        self.ok("connect", fields).await["session"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The run `next_work` hands to the session.
    pub async fn work(&self, session: &str) -> Work {
        let next = self.ok("next_work", json!({ "session": session })).await;
        assert_eq!(next["status"], "work", "{next}");
        Work {
            run: next["runId"].as_i64().unwrap(),
            token: next["leaseToken"].as_str().unwrap().to_owned(),
            context: next["context"].clone(),
        }
    }

    /// A builder session and the run it claims.
    pub async fn claimed(&self) -> Work {
        let session = self.session("builder", json!({})).await;
        self.work(&session).await
    }

    pub async fn run_status(&self, run: i64) -> String {
        sqlx::query_scalar("SELECT status FROM stage_runs WHERE id = $1")
            .bind(run)
            .fetch_one(self.pool())
            .await
            .unwrap()
    }
}
