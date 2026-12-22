#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_core::events::AppEvent;
use bauherr_core::record::schema::{RecordSource, RecordType, SourceForge};
use bauherr_forge::fake::{Failure, Op};
use bauherr_forge::{
    Comment, ForgeError, ForgeKind, ForgeWrite, Issue, IssueState, NewPullRequest, PullRequest,
    PullState,
};
use bauherr_server::forge_io::writer::{
    ForgeWriter, MirrorStore, Place, ProductTarget, Target, writer_for,
};
use bauherr_server::relations::sync::sync_relations;
use bauherr_server::store::events::read_events;
use bauherr_server::store::records::{NewRecord, StoredRecord, create_record};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use sqlx::types::Json;

use crate::common::{REPO, TestApp, World};

/// The Mirror writes of the writer, as plain upserts. The real ones belong to the mirror module.
pub struct TestMirror(pub PgPool);

struct Item<'a> {
    kind: &'a str,
    number: i64,
    title: &'a str,
    body: &'a str,
    state: &'a str,
    labels: &'a [String],
    closed_at: Option<DateTime<Utc>>,
    head_sha: Option<&'a str>,
    head_ref: Option<&'a str>,
    base_ref: Option<&'a str>,
}

impl TestMirror {
    async fn upsert(&self, place: &Place, item: Item<'_>, now: DateTime<Utc>) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO mirror_items
               (workspace_id, source_id, product_id, repo, number, kind, title, body, state, labels,
                forge_closed_at, head_sha, head_ref, base_ref, synced_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
             ON CONFLICT (workspace_id, repo, number) DO UPDATE SET
               title = excluded.title, body = excluded.body, state = excluded.state,
               labels = excluded.labels, forge_closed_at = excluded.forge_closed_at,
               head_sha = excluded.head_sha, head_ref = excluded.head_ref, base_ref = excluded.base_ref,
               synced_at = excluded.synced_at, gone_at = NULL",
        )
        .bind(place.workspace)
        .bind(place.source)
        .bind(place.product)
        .bind(&place.repo)
        .bind(item.number)
        .bind(item.kind)
        .bind(item.title)
        .bind(item.body)
        .bind(item.state)
        .bind(Json(item.labels))
        .bind(item.closed_at)
        .bind(item.head_sha)
        .bind(item.head_ref)
        .bind(item.base_ref)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(())
    }
}

#[async_trait]
impl MirrorStore for TestMirror {
    async fn upsert_issue(
        &self,
        place: &Place,
        issue: &Issue,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()> {
        let item = Item {
            kind: "issue",
            number: issue.number,
            title: &issue.title,
            body: &issue.body,
            state: match issue.state {
                IssueState::Open => "open",
                IssueState::Closed => "closed",
            },
            labels: &issue.labels,
            closed_at: issue.closed_at,
            head_sha: None,
            head_ref: None,
            base_ref: None,
        };
        self.upsert(place, item, now).await
    }

    async fn upsert_pull(
        &self,
        place: &Place,
        pull: &PullRequest,
        now: DateTime<Utc>,
    ) -> sqlx::Result<()> {
        let item = Item {
            kind: "pr",
            number: pull.number,
            title: &pull.title,
            body: &pull.body,
            state: match pull.state {
                PullState::Open => "open",
                PullState::Closed => "closed",
                PullState::Merged => "merged",
            },
            labels: &pull.labels,
            closed_at: pull.closed_at,
            head_sha: Some(&pull.head_sha),
            head_ref: Some(&pull.head),
            base_ref: Some(&pull.base),
        };
        self.upsert(place, item, now).await
    }

    async fn upsert_comment(
        &self,
        workspace: i64,
        item: i64,
        comment: &Comment,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO mirror_comments
               (workspace_id, item_id, forge_id, author, body, forge_created_at, forge_updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (item_id, forge_id) DO UPDATE SET
               body = excluded.body, forge_updated_at = excluded.forge_updated_at",
        )
        .bind(workspace)
        .bind(item)
        .bind(&comment.id)
        .bind(&comment.author)
        .bind(&comment.body)
        .bind(comment.created_at)
        .bind(comment.updated_at)
        .execute(&self.0)
        .await?;
        Ok(())
    }
}

pub fn source(repo: &str, number: i64) -> RecordSource {
    RecordSource {
        forge: SourceForge::Github,
        repo: repo.to_owned(),
        number,
        reporter: "jo".to_owned(),
        reporter_role: None,
        external: false,
        backlog: false,
        adopted: None,
        readiness: None,
        alert: None,
    }
}

/// The error GitHub answers a call with.
pub fn github(method: &str, status: u16, detail: &str) -> ForgeError {
    ForgeError::from_status(
        ForgeKind::Github,
        method,
        "/repos/acme/app/x",
        status,
        detail,
    )
}

/// `error` on the next `times` calls of `op` (every call when `None`).
pub fn failing(op: Op, error: ForgeError, times: Option<u32>) -> Failure {
    Failure {
        op,
        error,
        repo: None,
        number: None,
        times,
        after_effect: false,
    }
}

/// One Workspace with an active Product on `REPO`, the fake forge, and a writer over both.
pub struct Bench {
    pub app: TestApp,
    pub world: World,
    pub writer: ForgeWriter,
    pub mirror: Arc<TestMirror>,
}

impl Bench {
    pub async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool);
        let world = World::seed(&app.pool, "alpha").await;
        let mirror = Arc::new(TestMirror(app.pool.clone()));
        let writer = writer_for(
            app.pool.clone(),
            app.state.forges.clone(),
            app.clock.clone(),
            mirror.clone(),
        );
        Self {
            app,
            world,
            writer,
            mirror,
        }
    }

    pub fn place(&self) -> Place {
        Place {
            workspace: self.world.workspace,
            product: self.world.product,
            source: self.world.source,
            repo: REPO.to_owned(),
        }
    }

    pub fn product(&self) -> ProductTarget {
        ProductTarget {
            workspace: self.world.workspace,
            product: self.world.product,
        }
    }

    /// Issues titled as given, numbered from the next free number of `REPO`.
    pub async fn issues(&self, titles: &[&str]) {
        for title in titles {
            let new = bauherr_forge::NewIssue {
                title: (*title).to_owned(),
                ..Default::default()
            };
            self.app.forge.create_issue(REPO, new).await.unwrap();
        }
    }

    /// Copies every issue and pull request of `REPO` into the Mirror, then the relations of every issue,
    /// as a sync would.
    pub async fn sync(&self) {
        let (place, now) = (self.place(), self.app.state.clock.now());
        let issues = self.app.forge.issues(REPO);
        for issue in &issues {
            self.mirror.upsert_issue(&place, issue, now).await.unwrap();
        }
        for pull in self.app.forge.pull_requests(REPO) {
            self.mirror.upsert_pull(&place, &pull, now).await.unwrap();
        }
        let mut conn = self.app.pool.acquire().await.unwrap();
        for issue in &issues {
            let item = self.item(issue.number).await;
            sync_relations(&mut conn, self.world.workspace, REPO, item, issue)
                .await
                .unwrap();
        }
    }

    /// The mirrored item of issue or pull request `number` of `REPO`.
    pub async fn item(&self, number: i64) -> i64 {
        sqlx::query_scalar(
            "SELECT id FROM mirror_items WHERE workspace_id = $1 AND repo = $2 AND number = $3",
        )
        .bind(self.world.workspace)
        .bind(REPO)
        .bind(number)
        .fetch_one(&self.app.pool)
        .await
        .unwrap()
    }

    /// A new record for issue `number` of `REPO`.
    pub async fn record(&self, number: i64) -> StoredRecord {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let new = NewRecord {
            workspace: self.world.workspace,
            product: self.world.product,
            source: source(REPO, number),
            kind: RecordType::Bug,
        };
        create_record(&mut conn, &new).await.unwrap()
    }

    pub async fn target(&self, record: &StoredRecord, number: i64) -> Target {
        Target {
            record_id: record.id,
            item_id: self.item(number).await,
        }
    }

    pub async fn events(&self, record: i64) -> Vec<AppEvent> {
        let stored = read_events(&self.app.pool, record).await.unwrap();
        stored.into_iter().map(|stored| stored.event).collect()
    }

    /// The types of the `forge.write.*` events of the record, in order.
    pub async fn write_events(&self, record: i64) -> Vec<&'static str> {
        let events = self.events(record).await;
        events
            .iter()
            .map(|event| event.kind().as_str())
            .filter(|kind| kind.starts_with("forge.write."))
            .collect()
    }

    /// Every stored edge as (from item, to item, type), oldest first.
    pub async fn edges(&self) -> Vec<(i64, i64, String)> {
        sqlx::query_as("SELECT from_item_id, to_item_id, type FROM ticket_relations ORDER BY id")
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }

    pub async fn set_product_state(&self, state: &str) {
        sqlx::query("UPDATE products SET state = $2 WHERE id = $1")
            .bind(self.world.product)
            .bind(state)
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    /// One column of the mirrored item `number`, as text.
    pub async fn mirrored(&self, number: i64, column: &str) -> Option<String> {
        let sql = match column {
            "state" => "SELECT state FROM mirror_items WHERE id = $1",
            "head_sha" => "SELECT head_sha FROM mirror_items WHERE id = $1",
            "head_ref" => "SELECT head_ref FROM mirror_items WHERE id = $1",
            "labels" => "SELECT labels::text FROM mirror_items WHERE id = $1",
            "closed_at" => "SELECT forge_closed_at::text FROM mirror_items WHERE id = $1",
            other => panic!("no column {other}"),
        };
        sqlx::query_scalar(sql)
            .bind(self.item(number).await)
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }
}

pub const ISSUE: i64 = 1;
pub const PULL: i64 = 2;

pub struct Setup {
    pub bench: Bench,
    pub sha: String,
    pub record: StoredRecord,
    pub issue: Target,
    pub pull: Target,
}

/// Issue 1 with a stage label, pull request 2 from branch `fix`, both mirrored, and the record of the issue.
pub async fn setup(pool: PgPool) -> Setup {
    let bench = Bench::new(pool).await;
    let forge = &bench.app.forge;
    let labels = ["bug", "bauherr:stage:intake"].map(str::to_owned).to_vec();
    let new = bauherr_forge::NewIssue {
        title: "broken".to_owned(),
        body: String::new(),
        labels,
    };
    forge.create_issue(REPO, new).await.unwrap();
    forge.create_branch(REPO, "fix", None).unwrap();
    let sha = forge.commit(REPO, "fix", "a.txt", "x").unwrap();
    forge
        .open_pull_request(REPO, pull_request("p", "", "fix"))
        .await
        .unwrap();
    bench.sync().await;
    let record = bench.record(ISSUE).await;
    let issue = bench.target(&record, ISSUE).await;
    let pull = bench.target(&record, PULL).await;
    Setup {
        bench,
        sha,
        record,
        issue,
        pull,
    }
}

pub fn pull_request(title: &str, body: &str, head: &str) -> NewPullRequest {
    NewPullRequest {
        title: title.to_owned(),
        body: body.to_owned(),
        head: head.to_owned(),
        base: "main".to_owned(),
    }
}
