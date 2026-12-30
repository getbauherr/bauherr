#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bauherr_core::events::{Actor, parse_event};
use bauherr_core::lifecycle::{CAPS, Config};
use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge};
use bauherr_forge::fake::{FakeForge, FakeOptions};
use bauherr_forge::{
    Check, Forge, ForgeError, ForgeWrite, Issue, NewIssue, NewPullRequest, PullRequest,
};
use bauherr_server::clock::{Clock, FixedClock};
use bauherr_server::error::ApiError;
use bauherr_server::mirror::sources::SourceRow;
use bauherr_server::mirror::store::ItemContext;
use bauherr_server::mirror::{
    BoxError, Engine, LiveNeighbours, Neighbours, Sync, SyncResult, react_to_items, sync_sources,
};
use bauherr_server::state::Forges;
use bauherr_server::store::events::{NewEvent, append_event};
use bauherr_server::store::records::{NewRecord, create_record};
use chrono::TimeDelta;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};

use crate::common::{REPO, TestApp, World};

pub fn config() -> Config {
    Config {
        caps: CAPS,
        risk_areas: Vec::new(),
        deploy_checks: false,
        deploy_names: Vec::new(),
        deploy_wait_minutes: 30,
        required_checks: false,
        required_check_names: Vec::new(),
        auto_close: false,
    }
}

/// An engine that hands out one config, or the forge error it was told to meet, and remembers what it was
/// asked to do.
pub struct RecordingEngine {
    pub config: Mutex<Config>,
    pub forge_error: Mutex<Option<ForgeError>>,
    pub advanced: Mutex<Vec<i64>>,
    pub statuses: Mutex<Vec<i64>>,
}

impl Default for RecordingEngine {
    fn default() -> Self {
        Self {
            config: Mutex::new(config()),
            forge_error: Mutex::default(),
            advanced: Mutex::default(),
            statuses: Mutex::default(),
        }
    }
}

#[async_trait]
impl Engine for RecordingEngine {
    async fn config_for(&self, _record_id: i64) -> Result<Config, BoxError> {
        if let Some(error) = self.forge_error.lock().unwrap().clone() {
            return Err(error.into());
        }
        Ok(self.config.lock().unwrap().clone())
    }

    async fn advance(&self, record_id: i64) -> Result<(), BoxError> {
        self.advanced.lock().unwrap().push(record_id);
        Ok(())
    }

    async fn write_status(&self, record_id: i64) -> Result<(), BoxError> {
        self.statuses.lock().unwrap().push(record_id);
        Ok(())
    }

    async fn slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        None
    }
}

/// The other slices behind the Mirror: remembers the calls, and reacts after a sync as the wiring will.
pub struct RecordingNeighbours {
    pool: PgPool,
    clock: Arc<FixedClock>,
    pub engine: RecordingEngine,
    pub relations: Mutex<Vec<i64>>,
    pub suggested: Mutex<Vec<Option<Vec<String>>>>,
    pub stored: Mutex<Vec<Vec<i64>>>,
}

#[async_trait]
impl Neighbours for RecordingNeighbours {
    async fn sync_relations(
        &self,
        _conn: &mut PgConnection,
        _context: &ItemContext,
        _item: i64,
        issue: &Issue,
    ) -> Result<(), BoxError> {
        self.relations.lock().unwrap().push(issue.number);
        Ok(())
    }

    async fn save_risk_suggestions(
        &self,
        _conn: &mut PgConnection,
        _source: i64,
        paths: Option<&[String]>,
    ) -> Result<(), BoxError> {
        self.suggested
            .lock()
            .unwrap()
            .push(paths.map(<[String]>::to_vec));
        Ok(())
    }

    async fn after_stored(&self, _source: &SourceRow, items: &[i64]) -> Result<(), BoxError> {
        self.stored.lock().unwrap().push(items.to_vec());
        react_to_items(&self.pool, &self.engine, self.clock.now(), items).await?;
        Ok(())
    }
}

struct OneForge(Arc<FakeForge>);

#[async_trait]
impl Forges for OneForge {
    async fn forge(&self, _connection_id: i64) -> Result<Arc<dyn Forge>, ApiError> {
        Ok(self.0.clone())
    }
}

/// One Workspace with the ticket source `REPO`, the fake forge of the app acting as `jo` and the Mirror's
/// neighbours recorded.
pub struct Mirror {
    pub app: TestApp,
    pub world: World,
    pub forge: Arc<FakeForge>,
    forges: OneForge,
    pub neighbours: RecordingNeighbours,
}

impl Mirror {
    pub async fn new(pool: PgPool) -> Self {
        let options = FakeOptions {
            user: Some("jo".to_owned()),
            ..FakeOptions::default()
        };
        Self::with_forge(pool, options).await
    }

    pub async fn with_forge(pool: PgPool, options: FakeOptions) -> Self {
        let world = World::seed(&pool, "alpha").await;
        let app = TestApp::with_forge(pool.clone(), options);
        let forge = app.forge.clone();
        let neighbours = RecordingNeighbours {
            pool,
            clock: app.clock.clone(),
            engine: RecordingEngine::default(),
            relations: Mutex::default(),
            suggested: Mutex::default(),
            stored: Mutex::default(),
        };
        Self {
            app,
            world,
            forges: OneForge(forge.clone()),
            forge,
            neighbours,
        }
    }

    pub fn forge(&self) -> &FakeForge {
        &self.forge
    }

    pub fn deps(&self) -> Sync<'_> {
        Sync {
            pool: &self.app.pool,
            forges: &self.forges,
            clock: self.app.clock.as_ref(),
            neighbours: &self.neighbours,
        }
    }

    pub async fn sync(&self) -> SyncResult {
        sync_sources(&self.deps()).await.unwrap()
    }

    /// A sync as the worker runs it: relations are stored and the Tickets react through the engine of the
    /// app, which writes to the fake forge.
    pub async fn sync_live(&self) -> SyncResult {
        let neighbours = LiveNeighbours::new(self.app.state.clone());
        sync_sources(&neighbours.sync()).await.unwrap()
    }

    /// Syncs until every source finished its first import.
    pub async fn settle(&self) {
        for _ in 0..10 {
            self.sync().await;
            let importing: i64 =
                sqlx::query_scalar("SELECT count(*) FROM ticket_sources WHERE imported_at IS NULL")
                    .fetch_one(&self.app.pool)
                    .await
                    .unwrap();
            if importing == 0 {
                return;
            }
        }
    }

    pub fn later(&self, by: TimeDelta) {
        self.app.clock.advance(by);
    }

    pub async fn issue(&self, title: &str) -> Issue {
        let issue = NewIssue {
            title: title.to_owned(),
            body: String::new(),
            labels: Vec::new(),
        };
        self.forge().create_issue(REPO, issue).await.unwrap()
    }

    /// A pull request from a new branch `head` with one commit; returns it with its head commit.
    pub async fn pull(&self, head: &str, body: &str) -> (PullRequest, String) {
        self.forge().create_branch(REPO, head, None).unwrap();
        let sha = self.forge().commit(REPO, head, "a.txt", "x").unwrap();
        let pull = NewPullRequest {
            title: "Fix".to_owned(),
            body: body.to_owned(),
            head: head.to_owned(),
            base: "main".to_owned(),
        };
        let pull = self.forge().open_pull_request(REPO, pull).await.unwrap();
        (pull, sha)
    }

    /// The rows of a table as JSON, for the columns a test names.
    pub async fn rows(&self, sql: &'static str) -> Vec<Value> {
        sqlx::query_scalar(sql)
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }

    pub async fn items(&self) -> Vec<Value> {
        self.rows("SELECT to_jsonb(i) FROM mirror_items i ORDER BY repo, number")
            .await
    }

    pub async fn numbers(&self, repo: &str) -> Vec<i64> {
        sqlx::query_scalar(
            "SELECT number::bigint FROM mirror_items WHERE repo = $1 ORDER BY number",
        )
        .bind(repo)
        .fetch_all(&self.app.pool)
        .await
        .unwrap()
    }

    pub async fn source(&self, id: i64) -> Value {
        sqlx::query_scalar("SELECT to_jsonb(s) FROM ticket_sources s WHERE id = $1")
            .bind(id)
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }

    /// A Ticket of issue `number` in `REPO`, reported by `jo`.
    pub async fn ticket(&self, number: i64) -> i64 {
        let new = NewRecord {
            workspace: self.world.workspace,
            product: self.world.product,
            source: RecordSource {
                forge: SourceForge::Github,
                repo: REPO.to_owned(),
                number,
                reporter: "jo".to_owned(),
                reporter_role: None,
                external: false,
                backlog: false,
                adopted: None,
                readiness: None,
                alert: None,
            },
            kind: RecordType::Bug,
        };
        let mut conn = self.app.pool.acquire().await.unwrap();
        create_record(&mut conn, &new).await.unwrap().id
    }

    pub async fn append(&self, record: i64, kind: &str, data: Value) {
        let new = NewEvent {
            event: parse_event(kind, Some(&data)).unwrap(),
            actor: Actor::Factory,
            actor_id: None,
        };
        append_event(&self.app.pool, record, &new).await.unwrap();
    }

    pub async fn event_types(&self, record: i64) -> Vec<String> {
        sqlx::query_scalar("SELECT type FROM events WHERE record_id = $1 ORDER BY id")
            .bind(record)
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }
}

pub fn check(name: &str, status: &str, conclusion: Option<&str>) -> Check {
    Check {
        name: name.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        ..Check::default()
    }
}
