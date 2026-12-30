#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod auth;
pub mod oidc;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::http::header::{CONTENT_TYPE, ORIGIN};
use axum::http::{HeaderMap, Request, StatusCode};
use bauherr_forge::Forge;
use bauherr_forge::fake::{FakeForge, FakeOptions};
use bauherr_server::api;
use bauherr_server::clock::FixedClock;
use bauherr_server::config::Config;
use bauherr_server::error::ApiError;
use bauherr_server::forge_io::connect::Connector;
use bauherr_server::state::{
    AppState, ChatTurn, Forges, Llm, LlmError, Merge, MergeError, MergeTarget, Seams, Tier,
};
use chrono::{DateTime, Utc};
use clap::Parser;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub const NOW: &str = "2026-11-19T10:00:00Z";
pub const ORIGIN_URL: &str = "http://localhost:3000";
pub const REPO: &str = "acme/app";

pub fn at(iso: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(iso).unwrap().to_utc()
}

/// The server with every outside dependency replaced: clock fixed at `NOW`, fake forge, scripted model,
/// recording merge. The state is joined as a running server joins it: its engine writes to the fake forge
/// and into the Mirror. Build it from the pool `#[sqlx::test]` hands the test.
pub struct TestApp {
    pub pool: PgPool,
    pub state: AppState,
    pub clock: Arc<FixedClock>,
    pub forge: Arc<FakeForge>,
    pub llm: Arc<ScriptedLlm>,
    pub merge: Arc<RecordingMerge>,
}

impl TestApp {
    pub fn new(pool: PgPool) -> Self {
        Self::with_flags(pool, &[])
    }

    /// `flags` are command line settings of `Config`, for example `["--web-dist", dir]`.
    pub fn with_flags(pool: PgPool, flags: &[&str]) -> Self {
        Self::build(pool, flags, FakeOptions::default(), false)
    }

    /// As `new`, with a fake forge of the given options.
    pub fn with_forge(pool: PgPool, forge: FakeOptions) -> Self {
        Self::build(pool, &[], forge, false)
    }

    /// As `new`, but a pull request is merged by the forge writer on the fake forge, as a running server
    /// does; `merge` then records nothing.
    pub fn merging(pool: PgPool) -> Self {
        Self::build(pool, &[], FakeOptions::default(), true)
    }

    fn build(pool: PgPool, flags: &[&str], forge: FakeOptions, forge_merge: bool) -> Self {
        let required = [
            "bauherr",
            "--database-url",
            "postgres://unused",
            "--secret-key",
            "test-secret",
            "--encryption-key",
            "test-key",
            "--public-url",
            ORIGIN_URL,
        ];
        let config = Config::try_parse_from(required.iter().chain(flags))
            .unwrap()
            .normalized();
        let clock = Arc::new(FixedClock::new(at(NOW)));
        let forge = Arc::new(FakeForge::new(forge));
        let llm = Arc::new(ScriptedLlm::default());
        let merge = Arc::new(RecordingMerge::default());
        let keys = Arc::new(config.keys().unwrap());
        let connector = Connector::new(pool.clone(), keys.clone());
        #[cfg(feature = "fake-forge")]
        let connector = connector.with_fake(forge.clone());
        let seams = Seams {
            clock: clock.clone(),
            forges: Arc::new(OneForge(forge.clone())),
            connector: Arc::new(connector),
            llm: llm.clone(),
            merge: (!forge_merge).then(|| -> Arc<dyn Merge> { merge.clone() }),
        };
        let state = AppState::with(config, keys, pool.clone(), seams);
        Self {
            pool,
            state,
            clock,
            forge,
            llm,
            merge,
        }
    }

    pub fn router(&self) -> Router {
        api::router(self.state.clone())
    }

    pub async fn send(&self, request: Request<Body>) -> Reply {
        Reply::of(self.router().oneshot(request).await.unwrap()).await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    /// A `POST` the way the SPA sends it: same origin, JSON body.
    pub async fn post(&self, path: &str, body: &Value) -> Reply {
        let request = Request::post(path)
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(request).await
    }
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Reply {
    pub async fn of(response: axum::response::Response) -> Self {
        let (parts, body) = response.into_parts();
        Self {
            status: parts.status,
            headers: parts.headers,
            body: to_bytes(body, usize::MAX).await.unwrap(),
        }
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.body.to_vec()).unwrap()
    }
}

struct OneForge(Arc<FakeForge>);

#[async_trait]
impl Forges for OneForge {
    async fn forge(&self, _connection_id: i64) -> Result<Arc<dyn Forge>, ApiError> {
        Ok(self.0.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmCall {
    pub workspace_id: i64,
    pub tier: Tier,
    pub system: String,
    pub turns: Vec<ChatTurn>,
}

/// A model that answers what the test queued, in order, and remembers what it was asked.
#[derive(Default)]
pub struct ScriptedLlm {
    answers: Mutex<VecDeque<Result<String, LlmError>>>,
    calls: Mutex<Vec<LlmCall>>,
}

impl ScriptedLlm {
    pub fn answer(&self, text: impl Into<String>) {
        self.answers.lock().unwrap().push_back(Ok(text.into()));
    }

    pub fn fail(&self, error: LlmError) {
        self.answers.lock().unwrap().push_back(Err(error));
    }

    pub fn calls(&self) -> Vec<LlmCall> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl Llm for ScriptedLlm {
    async fn complete(
        &self,
        workspace_id: i64,
        tier: Tier,
        system: &str,
        turns: &[ChatTurn],
    ) -> Result<String, LlmError> {
        self.calls.lock().unwrap().push(LlmCall {
            workspace_id,
            tier,
            system: system.to_owned(),
            turns: turns.to_vec(),
        });
        self.answers.lock().unwrap().pop_front().unwrap_or_else(|| {
            Err(LlmError::ModelUnavailable(
                "the test queued no answer".to_owned(),
            ))
        })
    }
}

/// A merge that answers `sha-<pr>` and remembers its targets; `refuse` makes the next one fail.
#[derive(Default)]
pub struct RecordingMerge {
    merged: Mutex<Vec<MergeTarget>>,
    refusal: Mutex<Option<MergeError>>,
}

impl RecordingMerge {
    pub fn refuse(&self, error: MergeError) {
        *self.refusal.lock().unwrap() = Some(error);
    }

    pub fn merged(&self) -> Vec<MergeTarget> {
        self.merged.lock().unwrap().clone()
    }
}

#[async_trait]
impl Merge for RecordingMerge {
    async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError> {
        if let Some(error) = self.refusal.lock().unwrap().take() {
            return Err(error);
        }
        self.merged.lock().unwrap().push(target.clone());
        Ok(format!("sha-{}", target.pr))
    }
}

pub async fn workspace(pool: &PgPool, slug: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO workspaces (name, slug) VALUES ($1, $1) RETURNING id")
        .bind(slug)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// `role` is `admin`, `bauherr` or `product-owner`.
pub async fn account(pool: &PgPool, email: &str, role: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO accounts (email, role) VALUES ($1, $2) RETURNING id")
        .bind(email)
        .bind(role)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// `scope` is `workspace`, or `products` for a membership that reaches only assigned Products.
pub async fn membership(pool: &PgPool, account: i64, workspace: i64, scope: &str) {
    sqlx::query("INSERT INTO memberships (account_id, workspace_id, scope) VALUES ($1, $2, $3)")
        .bind(account)
        .bind(workspace)
        .bind(scope)
        .execute(pool)
        .await
        .unwrap();
}

pub async fn assignment(pool: &PgPool, account: i64, workspace: i64, product: i64) {
    sqlx::query(
        "INSERT INTO assignments (account_id, workspace_id, product_id) VALUES ($1, $2, $3)",
    )
    .bind(account)
    .bind(workspace)
    .bind(product)
    .execute(pool)
    .await
    .unwrap();
}

/// An active Product worked by agent sessions.
pub async fn product(pool: &PgPool, workspace: i64, slug: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO products (workspace_id, name, slug, state) VALUES ($1, $2, $2, 'active') RETURNING id",
    )
    .bind(workspace)
    .bind(slug)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `kind` is `github` or `gitlab`.
pub async fn connection(pool: &PgPool, workspace: i64, kind: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO connections (workspace_id, name, kind) VALUES ($1, $2, $2) RETURNING id",
    )
    .bind(workspace)
    .bind(kind)
    .fetch_one(pool)
    .await
    .unwrap()
}

pub async fn repository(pool: &PgPool, workspace: i64, product: i64, full_name: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO repositories (workspace_id, product_id, full_name) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(workspace)
    .bind(product)
    .bind(full_name)
    .fetch_one(pool)
    .await
    .unwrap()
}

pub async fn ticket_source(
    pool: &PgPool,
    workspace: i64,
    product: i64,
    connection: i64,
    repo: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO ticket_sources (workspace_id, product_id, connection_id, repo) VALUES ($1, $2, $3, $4)
         RETURNING id",
    )
    .bind(workspace)
    .bind(product)
    .bind(connection)
    .bind(repo)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// One Workspace with everything a ticket needs: an Admin who is a member, an active Product, a GitHub
/// Connection, the repository `REPO` and its ticket source.
#[derive(Debug, Clone, Copy)]
pub struct World {
    pub workspace: i64,
    pub account: i64,
    pub product: i64,
    pub connection: i64,
    pub repository: i64,
    pub source: i64,
}

impl World {
    /// `slug` names the Workspace; the Product slug is `p`, the Admin `<slug>@example.com`.
    pub async fn seed(pool: &PgPool, slug: &str) -> Self {
        let workspace = workspace(pool, slug).await;
        let account = account(pool, &format!("{slug}@example.com"), "admin").await;
        membership(pool, account, workspace, "workspace").await;
        let product = product(pool, workspace, "p").await;
        let connection = connection(pool, workspace, "github").await;
        Self {
            workspace,
            account,
            product,
            connection,
            repository: repository(pool, workspace, product, REPO).await,
            source: ticket_source(pool, workspace, product, connection, REPO).await,
        }
    }
}

pub struct NewRecord<'a> {
    /// Issue number in `REPO`.
    pub number: i32,
    pub stage: &'a str,
    pub waiting_on: &'a str,
    /// The record document.
    pub data: Value,
    /// Events in order: type, actor (`owner`, `factory`, `agent`, `reporter`), data.
    pub events: &'a [(&'a str, &'a str, Value)],
}

/// Inserts a record of `world` with its events; all timestamps are `now`.
pub async fn record(pool: &PgPool, world: &World, now: DateTime<Utc>, new: NewRecord<'_>) -> i64 {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO records
           (workspace_id, product_id, source_forge, source_repo, source_number, stage, waiting_on, data,
            created_at, updated_at)
         VALUES ($1, $2, 'github', $3, $4, $5, $6, $7, $8, $8)
         RETURNING id",
    )
    .bind(world.workspace)
    .bind(world.product)
    .bind(REPO)
    .bind(new.number)
    .bind(new.stage)
    .bind(new.waiting_on)
    .bind(&new.data)
    .bind(now)
    .fetch_one(pool)
    .await
    .unwrap();
    for (kind, actor, data) in new.events {
        event(pool, world.workspace, id, now, kind, actor, data).await;
    }
    id
}

pub async fn event(
    pool: &PgPool,
    workspace: i64,
    record: i64,
    now: DateTime<Utc>,
    kind: &str,
    actor: &str,
    data: &Value,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO events (workspace_id, record_id, type, actor, data, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $6)
         RETURNING id",
    )
    .bind(workspace)
    .bind(record)
    .bind(kind)
    .bind(actor)
    .bind(data)
    .bind(now)
    .fetch_one(pool)
    .await
    .unwrap()
}
