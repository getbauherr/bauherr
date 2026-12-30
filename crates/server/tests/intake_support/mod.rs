#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_core::events::Stage;
use bauherr_core::lifecycle::Config;
use bauherr_server::engine::{Engine, Outside, lifecycle_config};
use bauherr_server::intake::{self, Sweep};
use bauherr_server::mirror::{BoxError, Engine as Reactions};
use bauherr_server::store::records::StoredRecord;
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::common::REPO;
use crate::engine_support::{Rig, Wiring};

pub struct Wired;

#[async_trait]
impl Outside for Wired {
    async fn start_refusal(
        &self,
        conn: &mut PgConnection,
        stored: &StoredRecord,
        stage: Stage,
    ) -> sqlx::Result<Option<String>> {
        intake::start_refusal(conn, stored, stage).await
    }

    async fn parked_near(&self, conn: &mut PgConnection, record_id: i64) -> sqlx::Result<Vec<i64>> {
        intake::parked_near(conn, record_id).await
    }
}

pub struct Advancing {
    pub engine: Engine,
    pub pool: PgPool,
}

#[async_trait]
impl Reactions for Advancing {
    async fn config_for(&self, record_id: i64) -> Result<Config, BoxError> {
        Ok(lifecycle_config(&self.pool, record_id).await?)
    }

    async fn advance(&self, record_id: i64) -> Result<(), BoxError> {
        Ok(self.engine.advance(record_id).await?)
    }

    async fn write_status(&self, _record_id: i64) -> Result<(), BoxError> {
        Ok(())
    }

    async fn slot(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        None
    }
}

/// A forge item to put into the Mirror.
#[derive(Clone)]
pub struct Item {
    pub number: i32,
    pub kind: &'static str,
    pub author: &'static str,
    pub trusted: bool,
    pub bot: bool,
    pub labels: Vec<&'static str>,
    pub assignees: Vec<&'static str>,
    pub state: &'static str,
    pub gone: bool,
    pub age: TimeDelta,
    pub title: String,
    pub body: String,
    pub head_sha: Option<&'static str>,
    pub draft: bool,
    pub closes: Vec<i32>,
}

impl Item {
    pub fn issue(number: i32) -> Self {
        Self {
            number,
            kind: "issue",
            author: "jo",
            trusted: true,
            bot: false,
            labels: Vec::new(),
            assignees: Vec::new(),
            state: "open",
            gone: false,
            age: TimeDelta::hours(1),
            title: format!("Issue {number}"),
            body: String::new(),
            head_sha: None,
            draft: false,
            closes: Vec::new(),
        }
    }

    pub fn outsider(number: i32, author: &'static str) -> Self {
        Self {
            author,
            trusted: false,
            ..Self::issue(number)
        }
    }

    pub fn pull(number: i32, closes: &[i32]) -> Self {
        Self {
            kind: "pr",
            head_sha: Some("abc123"),
            closes: closes.to_vec(),
            ..Self::issue(number)
        }
    }

    pub fn labelled(self, label: &'static str) -> Self {
        Self {
            labels: vec![label],
            ..self
        }
    }

    pub fn aged(self, age: TimeDelta) -> Self {
        Self { age, ..self }
    }

    pub fn titled(self, title: &str, body: &str) -> Self {
        Self {
            title: title.to_owned(),
            body: body.to_owned(),
            ..self
        }
    }
}

pub struct Setup {
    pub rig: Rig,
}

pub fn now() -> DateTime<Utc> {
    crate::common::at(crate::common::NOW)
}

impl Setup {
    /// A Workspace whose Product connected its repository 30 days ago and finished the first import.
    pub async fn new(pool: PgPool) -> Self {
        let rig = Rig::with(pool, Wiring::Writer, Arc::new(Wired)).await;
        let setup = Self { rig };
        sqlx::query("UPDATE ticket_sources SET imported_at = $2 WHERE id = $1")
            .bind(setup.rig.bench.world.source)
            .bind(now())
            .execute(setup.pool())
            .await
            .unwrap();
        setup.connected_ago(TimeDelta::days(30)).await;
        setup
    }

    pub fn pool(&self) -> &PgPool {
        self.rig.pool()
    }

    pub fn product(&self) -> i64 {
        self.rig.bench.world.product
    }

    pub async fn connected_ago(&self, ago: TimeDelta) {
        sqlx::query("UPDATE products SET connected_at = $2 WHERE id = $1")
            .bind(self.product())
            .bind(now() - ago)
            .execute(self.pool())
            .await
            .unwrap();
    }

    pub async fn set_product(&self, sql: &'static str) {
        self.rig.set_product(sql).await;
    }

    pub async fn put(&self, item: Item) -> i64 {
        let world = self.rig.bench.world;
        sqlx::query_scalar(
            "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, body, state,
               author, author_trusted, author_is_bot, labels, assignees, forge_created_at, head_sha, draft, closes,
               gone_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
               CASE WHEN $19 THEN $20 END)
             RETURNING id",
        )
        .bind(world.workspace)
        .bind(world.source)
        .bind(world.product)
        .bind(REPO)
        .bind(item.number)
        .bind(item.kind)
        .bind(&item.title)
        .bind(&item.body)
        .bind(item.state)
        .bind(item.author)
        .bind(item.trusted)
        .bind(item.bot)
        .bind(json!(item.labels))
        .bind(json!(item.assignees))
        .bind(now() - item.age)
        .bind(item.head_sha)
        .bind(item.draft)
        .bind(json!(item.closes))
        .bind(item.gone)
        .bind(now())
        .fetch_one(self.pool())
        .await
        .unwrap()
    }

    pub async fn put_all(&self, items: impl IntoIterator<Item = Item>) {
        for item in items {
            self.put(item).await;
        }
    }

    pub async fn enter(&self) -> Vec<i64> {
        intake::enter_issues(self.pool(), &self.rig.engine, now())
            .await
            .unwrap()
    }

    /// The issue numbers that have a record, in creation order.
    pub async fn ticketed(&self) -> Vec<i64> {
        sqlx::query_scalar("SELECT source_number::bigint FROM records ORDER BY id")
            .fetch_all(self.pool())
            .await
            .unwrap()
    }

    pub async fn id_of(&self, number: i32) -> i64 {
        sqlx::query_scalar("SELECT id FROM records WHERE source_number = $1")
            .bind(number)
            .fetch_one(self.pool())
            .await
            .unwrap()
    }

    pub async fn source_of(&self, number: i32) -> Value {
        sqlx::query_scalar("SELECT data -> 'source' FROM records WHERE source_number = $1")
            .bind(number)
            .fetch_one(self.pool())
            .await
            .unwrap()
    }

    pub async fn types(&self, record: i64) -> Vec<&'static str> {
        self.rig.view(record).await.types
    }

    pub fn reactions(&self) -> Advancing {
        Advancing {
            engine: self.rig.engine.clone(),
            pool: self.pool().clone(),
        }
    }

    pub fn sweep_deps<'a>(&'a self, reactions: &'a Advancing) -> Sweep<'a> {
        Sweep {
            pool: self.pool(),
            engine: &self.rig.engine,
            reactions,
            writer: Some(&self.rig.bench.writer),
        }
    }
}

pub fn needs_info() -> serde_json::Value {
    json!({
        "outcome": "needs-info",
        "type": "bug",
        "reason": "unclear",
        "questions": [{ "text": "What happened?", "suggested": "It crashed" }],
    })
}

/// A ticket whose questions went to the reporter at `now()`.
pub async fn asked(setup: &Setup) -> i64 {
    let id = setup.rig.fresh().await;
    setup
        .rig
        .accepted(id, crate::engine_support::BUILDER, &needs_info())
        .await;
    stamp(setup, id, 0).await;
    id
}

/// Dates the events of the record `id` at `now()` (those with an id above `after`).
pub async fn stamp(setup: &Setup, id: i64, after: i64) {
    sqlx::query("UPDATE events SET created_at = $1 WHERE record_id = $2 AND id > $3")
        .bind(now())
        .bind(id)
        .bind(after)
        .execute(setup.pool())
        .await
        .unwrap();
}
