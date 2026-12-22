#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use bauherr_core::releases::run_steps::ReleaseRun;
use bauherr_forge::fake::{FakeForge, Op};
use bauherr_forge::{Deployment, DeploymentState, ForgeError, ForgeRead, NewIssue, Release};
use bauherr_server::forge_io::writer::test_writer;
use bauherr_server::readiness::{Refresh, Refreshed, refresh_readiness};
use bauherr_server::releases::{
    ProductAt, ReleaseError, ReleasePanel, ReleaseStates, Releaser, ReleasesView, StartInput,
    release_panel, releases_page,
};
use serde_json::json;
use sqlx::PgPool;

use crate::common::{NewRecord, REPO, TestApp, World, at, record};
use crate::readiness_support::Readiness;
use crate::writer_support::{TestMirror, failing};

pub const NOW: &str = "2026-11-25T12:00:00Z";
pub const LINK: &str = "https://bauherr/releases";
pub const VERSION: &str = "v0.7.0";
const STAGING: &str =
    "on:\n  push:\n    branches: [main]\njobs:\n  deploy:\n    environment: staging\n";
const PRODUCTION: &str = "on:\n  workflow_dispatch:\n    inputs:\n      version:\n        required: true\njobs:\n  deploy:\n    environment: production\n";

/// A merged Ticket to seed: its issue, its merged pull request and its record.
pub struct Merge<'a> {
    pub title: &'a str,
    /// The pull request gets `500 + number`.
    pub number: i32,
    /// The tag of the record's one change.
    pub tag: &'a str,
    pub bug: bool,
    pub merged_at: &'a str,
    pub labels: &'a [&'a str],
    /// The owner accepted the result.
    pub accepted: bool,
}

impl<'a> Merge<'a> {
    pub fn visible(title: &'a str, number: i32) -> Self {
        Self {
            title,
            number,
            tag: "visible",
            bug: false,
            merged_at: "2026-11-22T10:00:00Z",
            labels: &[],
            accepted: false,
        }
    }
}

/// One Workspace with an active Product on `REPO`, the fake forge and a releaser over both. The clock
/// stands at `NOW`.
pub struct Rig {
    pub app: TestApp,
    pub world: World,
    pub releaser: Releaser,
    /// The commit staging runs.
    pub staging: String,
    /// The issue numbers of the two Tickets `setup` merged.
    pub issues: Vec<i64>,
}

impl Rig {
    pub async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool);
        app.clock.set(at(NOW));
        let world = World::seed(&app.pool, "alpha").await;
        let mirror = Arc::new(TestMirror(app.pool.clone()));
        let releaser = Releaser::new(&app.state, test_writer(&app.state, mirror));
        Self {
            app,
            world,
            releaser,
            staging: String::new(),
            issues: Vec::new(),
        }
    }

    /// A repository that released `v0.6.0`, has a staging and a production workflow and runs a newer
    /// commit on staging; two merged Tickets unless `merged` is false; read once.
    pub async fn setup(pool: PgPool, endpoint: bool, merged: bool) -> Self {
        let mut rig = Self::new(pool).await;
        let forge = &rig.app.forge;
        let base = forge.commit(REPO, "main", "base.txt", "base").unwrap();
        forge.set_commit_date(REPO, &base, at("2026-11-19T10:00:00Z"));
        forge.add_release(REPO, "v0.6.0", &base, "", Some(at("2026-11-19T10:00:00Z")));
        forge
            .commit(REPO, "main", ".github/workflows/staging.yml", STAGING)
            .unwrap();
        let head = forge
            .commit(REPO, "main", ".github/workflows/production.yml", PRODUCTION)
            .unwrap();
        forge.set_commit_date(REPO, &head, at("2026-11-24T10:00:00Z"));
        let staging = deployment(
            &head,
            "https://staging.example.com",
            DeploymentState::Success,
        );
        forge.set_deployment(REPO, "staging", Some(staging));
        let production = deployment(&base, "https://example.com", DeploymentState::Success);
        forge.set_deployment(REPO, "production", Some(production));
        forge.set_commit_endpoint(REPO, endpoint);
        rig.staging = head;
        if merged {
            let first = rig.merge(Merge::visible("Memory as documents", 1)).await;
            let fix = Merge {
                bug: true,
                ..Merge::visible("Sign-in works again", 2)
            };
            rig.issues = vec![first, rig.merge(fix).await];
        }
        rig.refresh().await;
        rig
    }

    pub fn forge(&self) -> &FakeForge {
        &self.app.forge
    }

    pub fn at(&self) -> ProductAt {
        ProductAt {
            workspace: self.world.workspace,
            product: self.world.product,
        }
    }

    /// Seeds the merged Ticket and returns the number of its issue.
    pub async fn merge(&self, merge: Merge<'_>) -> i64 {
        let new = NewIssue {
            title: merge.title.to_owned(),
            body: String::new(),
            labels: Vec::new(),
        };
        let issue = self.forge().create_issue_as(REPO, "jo", new).number;
        let pr = 500 + merge.number;
        let number = i32::try_from(issue).unwrap();
        self.item(number, "issue", merge.title, "closed", None, &[])
            .await;
        self.item(
            pr,
            "pr",
            merge.title,
            "merged",
            Some(merge.merged_at),
            merge.labels,
        )
        .await;
        let kind = if merge.bug { "bug" } else { "change" };
        let change = json!({ "text": format!("{} works.", merge.title), "tag": merge.tag });
        let accepted = [("result.accepted", "owner", json!({}))];
        let new = NewRecord {
            number,
            stage: "ship",
            waiting_on: "nobody",
            data: json!({ "type": kind, "result": { "changes": [change] } }),
            events: if merge.accepted { &accepted } else { &[] },
        };
        let id = record(&self.app.pool, &self.world, at(NOW), new).await;
        sqlx::query("UPDATE records SET pr = $2 WHERE id = $1")
            .bind(id)
            .bind(pr)
            .execute(&self.app.pool)
            .await
            .unwrap();
        issue
    }

    pub async fn item(
        &self,
        number: i32,
        kind: &str,
        title: &str,
        state: &str,
        closed_at: Option<&str>,
        labels: &[&str],
    ) {
        sqlx::query(
            "INSERT INTO mirror_items (workspace_id, source_id, product_id, repo, number, kind, title, body, \
               state, labels, forge_closed_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, '', $8, $9, $10)",
        )
        .bind(self.world.workspace)
        .bind(self.world.source)
        .bind(self.world.product)
        .bind(REPO)
        .bind(number)
        .bind(kind)
        .bind(title)
        .bind(state)
        .bind(json!(labels))
        .bind(closed_at.map(at))
        .execute(&self.app.pool)
        .await
        .unwrap();
    }

    /// Reads the repository the way the daily check does, for this Product.
    pub async fn refresh(&self) -> Refreshed {
        let deps = Refresh {
            pool: &self.app.pool,
            forges: &*self.app.state.forges,
            neighbours: &Readiness,
            release_state: &ReleaseStates(self.app.pool.clone()),
            clock: self.app.clock.as_ref(),
        };
        let only = Some((self.world.workspace, self.world.product));
        refresh_readiness(&deps, only).await.unwrap()
    }

    pub async fn try_start(&self, version: &str) -> Result<ReleaseRun, ReleaseError> {
        let input = StartInput {
            at: self.at(),
            version: version.to_owned(),
            notes_link: LINK.to_owned(),
        };
        Ok(self.releaser.start(&input).await?.unwrap())
    }

    pub async fn start(&self) -> ReleaseRun {
        self.try_start(VERSION).await.unwrap()
    }

    /// The sentence a start is refused with.
    pub async fn refusal(&self, version: &str) -> String {
        match self.try_start(version).await {
            Err(ReleaseError::Refused(sentence)) => sentence,
            other => panic!("a refusal was expected, got {other:?}"),
        }
    }

    pub async fn advance(&self, id: i64) -> ReleaseRun {
        self.releaser.advance(id).await.unwrap().unwrap()
    }

    pub async fn panel(&self) -> ReleasePanel {
        let mut conn = self.app.pool.acquire().await.unwrap();
        release_panel(&mut conn, self.at(), at(NOW))
            .await
            .unwrap()
            .unwrap()
    }

    pub async fn page(&self) -> ReleasesView {
        let mut conn = self.app.pool.acquire().await.unwrap();
        releases_page(&mut conn, self.world.workspace, Some(self.world.product))
            .await
            .unwrap()
    }

    /// Production reports the staging commit in `state`.
    pub fn deployed(&self, state: DeploymentState) {
        let production = deployment(&self.staging, "https://example.com", state);
        self.forge()
            .set_deployment(REPO, "production", Some(production));
    }

    /// The next call of `op` is refused by the forge.
    pub fn fail_once(&self, op: Op) {
        let error = ForgeError::Rejected {
            message: "forge unavailable".to_owned(),
            status: 422,
        };
        self.forge().fail(failing(op, error, Some(1)));
    }

    /// Every release of the version on the forge, drafts included.
    pub fn releases_of(&self, version: &str) -> Vec<Release> {
        let all = self.forge().releases(REPO);
        all.into_iter()
            .filter(|release| release.tag == version)
            .collect()
    }

    pub async fn tags_named(&self, version: &str) -> usize {
        let tags = self.forge().list_tags(REPO).await.unwrap();
        tags.iter().filter(|tag| *tag == version).count()
    }

    /// How many comments on the issue say the version is released.
    pub async fn told(&self, issue: i64) -> usize {
        let comments = self
            .forge()
            .list_issue_comments(REPO, issue, None)
            .await
            .unwrap();
        let needle = format!("Released in {VERSION}");
        comments
            .iter()
            .filter(|comment| comment.body.contains(&needle))
            .count()
    }

    /// One tag, one release, one deploy start and one comment per Ticket: nothing was written twice.
    pub async fn assert_written_once(&self) {
        assert_eq!(self.tags_named(VERSION).await, 1);
        assert_eq!(self.releases_of(VERSION).len(), 1);
        assert_eq!(self.forge().deploy_starts(REPO).len(), 1);
        for issue in &self.issues {
            assert_eq!(self.told(*issue).await, 1, "issue {issue}");
        }
    }

    pub async fn assert_nothing_written(&self) {
        assert_eq!(self.tags_named(VERSION).await, 0);
        assert_eq!(self.releases_of(VERSION), []);
        assert_eq!(self.forge().deploy_starts(REPO), []);
    }
}

pub fn deployment(sha: &str, url: &str, state: DeploymentState) -> Deployment {
    Deployment {
        sha: sha.to_owned(),
        url: Some(url.to_owned()),
        state,
    }
}

/// The steps of a run as `id:status`.
pub fn states(run: &ReleaseRun) -> Vec<String> {
    run.steps
        .iter()
        .map(|step| format!("{}:{}", step.id, step.status))
        .collect()
}
