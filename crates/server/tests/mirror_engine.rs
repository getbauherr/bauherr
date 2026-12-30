#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use bauherr_core::fold::fold;
use bauherr_core::lifecycle::fold_options;
use bauherr_core::state::{Conflict, State};
use bauherr_forge::{CloseReason, ForgeRead, ForgeWrite};
use bauherr_server::engine::lifecycle_config;
use bauherr_server::store::events::read_events;
use common::REPO;
use mirror_support::{Mirror, check};
use serde_json::{Value, json};
use sqlx::PgPool;

/// A Ticket of issue 1 of an observing Product, as the TypeScript harness had it: nothing reaches the forge.
struct Scene {
    m: Mirror,
    record: i64,
    pr: i64,
    sha: String,
}

impl Scene {
    /// The issue and a pull request from branch `fix`, both mirrored; no event yet.
    async fn new(pool: PgPool, required_checks: Option<&str>) -> Self {
        let m = Mirror::new(pool).await;
        sqlx::query("UPDATE products SET state = 'observing', required_checks = $1")
            .bind(required_checks)
            .execute(&m.app.pool)
            .await
            .unwrap();
        m.issue("broken").await;
        let (pull, sha) = m.pull("fix", "").await;
        m.settle().await;
        let record = m.ticket(1).await;
        Self {
            m,
            record,
            pr: pull.number,
            sha,
        }
    }

    /// Patch `p1` built on the pull request, reviewed when asked, then one advance.
    async fn built(pool: PgPool, reviewed: bool) -> Self {
        let scene = Self::new(pool, Some("ci")).await;
        scene.to_built().await;
        if reviewed {
            let review =
                json!({ "runId": "9", "patchId": "p1", "headSha": scene.sha, "findings": 0 });
            scene.append("review.submitted", review).await;
        }
        scene
            .m
            .app
            .state
            .engine
            .advance(scene.record)
            .await
            .unwrap();
        scene
    }

    async fn to_built(&self) {
        let build = json!({ "runId": "2", "patchId": "p1", "headSha": self.sha, "pr": self.pr });
        let events = [
            ("intake.accepted", json!({})),
            ("brief.submitted", json!({ "runId": "1" })),
            ("brief.approved", json!({ "by": "rule" })),
            ("build.submitted", build),
        ];
        for (kind, data) in events {
            self.append(kind, data).await;
        }
    }

    async fn append(&self, kind: &str, data: Value) {
        self.m.append(self.record, kind, data).await;
    }

    async fn set_record(&self, sql: &'static str) {
        sqlx::query(sql).execute(&self.m.app.pool).await.unwrap();
    }

    async fn sync(&self, times: usize) {
        for _ in 0..times {
            self.m.sync_live().await;
        }
    }

    fn conflicting(&self, value: bool) {
        let forge = self.m.forge();
        forge.set_mergeable(REPO, self.pr, Some(value)).unwrap();
    }

    async fn count(&self, kind: &str) -> usize {
        let types = self.m.event_types(self.record).await;
        types.iter().filter(|found| *found == kind).count()
    }

    async fn state(&self) -> State {
        let pool = &self.m.app.pool;
        let config = lifecycle_config(pool, self.record).await.unwrap();
        let events = read_events(pool, self.record).await.unwrap();
        fold(
            events.iter().map(|stored| &stored.event),
            fold_options(&config),
        )
    }

    /// Stage and who the Ticket waits on.
    async fn at(&self) -> (String, String) {
        sqlx::query_as("SELECT stage, waiting_on FROM records WHERE id = $1")
            .bind(self.record)
            .fetch_one(&self.m.app.pool)
            .await
            .unwrap()
    }

    async fn stage(&self) -> String {
        self.at().await.0
    }

    /// Stage, role and status of every run of the Ticket, oldest first.
    async fn runs(&self) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT stage, role, status FROM stage_runs WHERE record_id = $1 ORDER BY id",
        )
        .bind(self.record)
        .fetch_all(&self.m.app.pool)
        .await
        .unwrap()
    }
}

fn run(stage: &str, role: &str, status: &str) -> (String, String, String) {
    (stage.to_owned(), role.to_owned(), status.to_owned())
}

#[sqlx::test]
async fn a_conflict_is_seen_on_the_next_sync_once_and_the_ticket_returns_to_build(pool: PgPool) {
    let scene = Scene::built(pool, true).await;
    scene.conflicting(false);

    scene.sync(1).await;

    assert_eq!(scene.count("pull.conflicted").await, 1);
    let conflict = Conflict {
        patch_id: "p1".to_owned(),
        base: "main".to_owned(),
    };
    assert_eq!(scene.state().await.conflict, Some(conflict));
    assert_eq!(scene.stage().await, "build");

    scene.sync(2).await;

    assert_eq!(scene.count("pull.conflicted").await, 1);
    assert_eq!(scene.runs().await, [run("build", "builder", "queued")]);
}

#[sqlx::test]
async fn a_pull_request_that_merges_cleanly_leaves_the_ticket_in_verify(pool: PgPool) {
    let scene = Scene::built(pool, true).await;
    scene.conflicting(true);

    scene.sync(1).await;

    assert_eq!(scene.count("pull.conflicted").await, 0);
    assert_eq!(scene.stage().await, "verify");
}

#[sqlx::test]
async fn a_conflict_ends_a_live_review_run_and_counts_no_verify_round(pool: PgPool) {
    let scene = Scene::built(pool, false).await;
    assert_eq!(scene.runs().await, [run("verify", "reviewer", "queued")]);
    scene.conflicting(false);

    scene.sync(1).await;

    assert_eq!(
        scene.runs().await,
        [
            run("verify", "reviewer", "released"),
            run("build", "builder", "queued")
        ]
    );
    assert_eq!(scene.count("run.released").await, 1);
    assert_eq!(scene.state().await.verify_rounds, 0);
}

#[sqlx::test]
async fn a_conflict_ends_a_live_verifier_run(pool: PgPool) {
    let scene = Scene::built(pool, true).await;
    scene.conflicting(true);
    let passed = vec![check("ci", "completed", Some("success"))];
    scene.m.forge().set_checks(REPO, &scene.sha, passed);
    scene.sync(1).await;
    assert_eq!(scene.runs().await, [run("verify", "verifier", "queued")]);

    scene
        .m
        .forge()
        .commit(REPO, "main", "m.txt", "moved")
        .unwrap();
    scene.conflicting(false);
    scene.sync(1).await;

    assert_eq!(
        scene.runs().await,
        [
            run("verify", "verifier", "released"),
            run("build", "builder", "queued")
        ]
    );
    assert_eq!(scene.state().await.verify_rounds, 0);
}

#[sqlx::test]
async fn a_conflict_returns_a_ticket_that_waits_to_merge_before_any_merge_is_tried(pool: PgPool) {
    let scene = Scene::built(pool, true).await;
    let passed = json!({ "patchId": "p1", "passed": true });
    scene.append("checks.finished", passed).await;
    let verdict = json!({ "runId": "10", "patchId": "p1", "headSha": scene.sha });
    scene.append("verify.passed", verdict).await;
    scene
        .set_record("UPDATE records SET stage = 'ship', waiting_on = 'owner'")
        .await;
    scene.conflicting(false);

    scene.sync(1).await;

    assert_eq!(scene.count("pull.conflicted").await, 1);
    assert_eq!(scene.count("ship.merged").await, 0);
    assert_eq!(scene.m.app.merge.merged(), []);
    assert_eq!(scene.stage().await, "build");
}

async fn asked(scene: &Scene) {
    let question = json!({ "kind": "question", "target": { "repo": REPO, "number": 1 } });
    scene.append("intake.asked", json!({ "round": 1 })).await;
    scene.append("forge.write.done", question).await;
    scene
        .set_record("UPDATE events SET created_at = '2025-12-01T00:00:00Z'")
        .await;
}

#[sqlx::test]
async fn a_reply_of_the_reporter_sends_the_ticket_back_to_intake_and_writes_nothing_to_the_forge(
    pool: PgPool,
) {
    let scene = Scene::new(pool, None).await;
    asked(&scene).await;
    let forge = scene.m.forge();
    forge.acting_as("jo");
    forge.comment_on_issue(REPO, 1, "answer").await.unwrap();

    scene.sync(3).await;

    assert_eq!(scene.count("reporter.replied").await, 1);
    assert_eq!(scene.at().await, ("intake".to_owned(), "agents".to_owned()));
    assert_eq!(scene.runs().await, [run("intake", "builder", "queued")]);
    assert_eq!(scene.count("forge.write.started").await, 0);
    let comments = forge.list_issue_comments(REPO, 1, None).await.unwrap();
    assert_eq!(comments.len(), 1);
}

#[sqlx::test]
async fn finished_checks_start_the_next_run_once(pool: PgPool) {
    let scene = Scene::new(pool, Some("ci")).await;
    scene.to_built().await;
    scene
        .set_record("UPDATE records SET stage = 'verify'")
        .await;
    let running = vec![check("ci", "in_progress", None)];
    scene.m.forge().set_checks(REPO, &scene.sha, running);
    scene.sync(1).await;
    assert_eq!(scene.count("checks.finished").await, 0);

    let passed = vec![check("ci", "completed", Some("success"))];
    scene.m.forge().set_checks(REPO, &scene.sha, passed);
    scene.sync(3).await;

    assert_eq!(scene.count("checks.finished").await, 1);
    assert_eq!(scene.count("run.started").await, 1);
    assert_eq!(scene.runs().await, [run("verify", "reviewer", "queued")]);
}

#[sqlx::test]
async fn an_issue_closed_on_the_forge_ends_the_ticket(pool: PgPool) {
    let scene = Scene::new(pool, None).await;
    let forge = scene.m.forge();
    forge
        .close_issue(REPO, 1, CloseReason::Completed)
        .await
        .unwrap();

    scene.sync(3).await;

    assert_eq!(scene.count("ticket.closed").await, 1);
    assert_eq!(scene.at().await.1, "nobody");
}
