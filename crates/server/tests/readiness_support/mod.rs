#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Mutex;

use async_trait::async_trait;
use bauherr_core::readiness::ReleaseMode;
use bauherr_forge::{ForgeRead, Issue};
use bauherr_server::clock::Clock;
use bauherr_server::mirror::sources::SourceRow;
use bauherr_server::mirror::store::ItemContext;
use bauherr_server::mirror::{BoxError, Neighbours};
use bauherr_server::readiness::{
    FactsFilter, ReadinessView, Refresh, Refreshed, ReleaseStateRefresh, readiness,
    refresh_readiness, save_risk_suggestions,
};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use chrono::TimeDelta;

use crate::common::{NewRecord, REPO, TestApp, World, record};

/// The Mirror's neighbours with the readiness side real and the rest silent.
pub struct Readiness;

#[async_trait]
impl Neighbours for Readiness {
    async fn sync_relations(
        &self,
        _conn: &mut PgConnection,
        _context: &ItemContext,
        _item: i64,
        _issue: &Issue,
    ) -> Result<(), BoxError> {
        Ok(())
    }

    async fn save_risk_suggestions(
        &self,
        conn: &mut PgConnection,
        source: i64,
        paths: Option<&[String]>,
    ) -> Result<(), BoxError> {
        save_risk_suggestions(conn, source, paths).await
    }

    async fn after_stored(&self, _source: &SourceRow, _items: &[i64]) -> Result<(), BoxError> {
        Ok(())
    }
}

/// The release state step of the daily check: counts its calls.
#[derive(Default)]
pub struct Releases {
    pub sources: Mutex<Vec<i64>>,
}

#[async_trait]
impl ReleaseStateRefresh for Releases {
    async fn refresh_release_state(
        &self,
        source: &SourceRow,
        _forge: &dyn ForgeRead,
    ) -> Result<(), BoxError> {
        self.sources.lock().unwrap().push(source.id);
        Ok(())
    }
}

/// One Workspace with a Product that requires check `ci`, has risk area `auth` and works with a runner, so
/// that only the facts of the repository are open.
pub struct Bench {
    pub app: TestApp,
    pub world: World,
    pub releases: Releases,
}

impl Bench {
    pub async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool);
        let world = World::seed(&app.pool, "alpha").await;
        sqlx::query(
            "UPDATE products SET required_checks = 'ci', risk_areas = '[\"auth\"]', executor = 'runner' \
             WHERE id = $1",
        )
        .bind(world.product)
        .execute(&app.pool)
        .await
        .unwrap();
        Self {
            app,
            world,
            releases: Releases::default(),
        }
    }

    pub fn filter(&self) -> FactsFilter {
        FactsFilter {
            workspace: self.world.workspace,
            product: self.world.product,
            now: self.app.clock.now(),
        }
    }

    pub async fn refresh(&self, only: bool) -> Refreshed {
        let deps = Refresh {
            pool: &self.app.pool,
            forges: &*self.app.state.forges,
            neighbours: &Readiness,
            release_state: &self.releases,
            clock: self.app.clock.as_ref(),
        };
        let only = only.then_some((self.world.workspace, self.world.product));
        refresh_readiness(&deps, only).await.unwrap()
    }

    pub async fn view(&self) -> ReadinessView {
        let mut conn = self.app.pool.acquire().await.unwrap();
        readiness(&mut conn, &self.filter()).await.unwrap().unwrap()
    }

    pub async fn sql(&self, statement: &'static str) {
        sqlx::query(statement)
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    pub async fn set_release_mode(&self, mode: ReleaseMode) {
        sqlx::query("UPDATE products SET release_mode = $2 WHERE id = $1")
            .bind(self.world.product)
            .bind(mode.as_str())
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    /// Holds the Connection until `at`, or lifts the hold.
    pub async fn hold_until(&self, at: Option<chrono::DateTime<chrono::Utc>>) {
        let limits = at.map_or_else(
            || json!({}),
            |at| json!({ "pausedUntil": bauherr_core::views::iso::iso(&at), "pauseReason": "rate-limit" }),
        );
        sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
            .bind(self.world.connection)
            .bind(limits)
            .execute(&self.app.pool)
            .await
            .unwrap();
    }
}

impl Bench {
    /// A mirrored open pull request `number` at `sha`, created `age` ago.
    pub async fn pull(&self, number: i32, sha: &str, age: TimeDelta) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, state, \
               head_sha, forge_created_at) \
             VALUES ($1, $2, $3, $4, $5, 'pr', 'pr', 'open', $6, $7) RETURNING id",
        )
        .bind(self.world.workspace)
        .bind(self.world.source)
        .bind(self.world.product)
        .bind(REPO)
        .bind(number)
        .bind(sha)
        .bind(self.app.clock.now() - age)
        .fetch_one(&self.app.pool)
        .await
        .unwrap()
    }

    pub async fn check_run(&self, item: i64, sha: &str) {
        sqlx::query(
            "INSERT INTO mirror_checks (workspace_id, item_id, sha, name) VALUES ($1, $2, $3, 'ci')",
        )
        .bind(self.world.workspace)
        .bind(item)
        .bind(sha)
        .execute(&self.app.pool)
        .await
        .unwrap();
    }

    /// A ticket in Verify whose pull request `pr` at `sha` was pushed `age` ago.
    pub async fn verifying(&self, number: i32, pr: i32, sha: &str, age: TimeDelta) -> i64 {
        let at = self.app.clock.now() - age;
        let push = json!({ "patchId": format!("p{number}"), "headSha": sha, "pr": pr });
        record(
            &self.app.pool,
            &self.world,
            at,
            NewRecord {
                number,
                stage: "verify",
                waiting_on: "agents",
                data: json!({}),
                events: &[("build.submitted", "agent", push)],
            },
        )
        .await
    }
}
