#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod mirror_support;

use std::fmt::Write as _;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bauherr_core::lifecycle::Role;
use bauherr_forge::{CloseReason, ForgeRead, ForgeWrite};
use bauherr_server::clock::Clock;
use bauherr_server::jobs::{Handlers, Tick, Worker};
use bauherr_server::mirror::hooks::MAX_BODY_BYTES;
use bauherr_server::runs::leases::{ClaimInput, claim};
use bauherr_server::secrets::encrypt;
use chrono::TimeDelta;
use common::{REPO, membership};
use hmac::{Hmac, KeyInit, Mac};
use mirror_support::{Mirror, check};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

const SECRET: &str = "test-hook-secret";

fn sign(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body);
    let mut signature = String::from("sha256=");
    for byte in mac.finalize().into_bytes() {
        write!(signature, "{byte:02x}").unwrap();
    }
    signature
}

fn about_issue(number: i64) -> Value {
    json!({ "repository": { "full_name": REPO }, "issue": { "number": number } })
}

fn about_pull(number: i64) -> Value {
    json!({ "repository": { "full_name": REPO }, "pull_request": { "number": number } })
}

/// The server as it runs: deliveries arrive over HTTP at the Connection of the Workspace, and the worker
/// runs the handlers of the build.
struct Site {
    m: Mirror,
    worker: Worker,
}

impl Site {
    async fn new(pool: PgPool) -> Self {
        let m = Mirror::new(pool).await;
        sqlx::query("UPDATE connections SET webhook_secret = $1")
            .bind(encrypt(&m.app.state.keys, SECRET).unwrap())
            .execute(&m.app.pool)
            .await
            .unwrap();
        let worker = Worker::new(m.app.state.clone(), Handlers::standard());
        Self { m, worker }
    }

    async fn post(&self, connection: &str, signature: &str, body: Vec<u8>) -> StatusCode {
        let request = Request::post(format!("/api/hooks/{connection}"))
            .header("x-github-event", "issues")
            .header("x-hub-signature-256", signature)
            .body(Body::from(body))
            .unwrap();
        self.m.app.send(request).await.status
    }

    /// A GitHub delivery of `event` with the signature of the Connection; answers 202.
    async fn deliver(&self, event: &str, body: &Value) {
        let body = body.to_string().into_bytes();
        let request = Request::post(format!("/api/hooks/{}", self.m.world.connection))
            .header("x-github-event", event)
            .header("x-hub-signature-256", sign(&body))
            .body(Body::from(body))
            .unwrap();
        assert_eq!(self.m.app.send(request).await.status, StatusCode::ACCEPTED);
    }

    async fn tick(&self) -> Tick {
        self.worker.tick().await.unwrap()
    }

    /// A Ticket of issue `number` whose Brief was approved by rule.
    async fn briefed(&self, number: i64) -> i64 {
        let record = self.m.ticket(number).await;
        self.m.append(record, "intake.accepted", json!({})).await;
        let brief = json!({ "runId": "1" });
        self.m.append(record, "brief.submitted", brief).await;
        let approved = json!({ "by": "rule" });
        self.m.append(record, "brief.approved", approved).await;
        record
    }

    /// A Ticket of issue 1 in Verify: its patch on a mirrored pull request is reviewed and waits for the
    /// required check `ci`. Returns the Ticket, the pull request and its head commit.
    async fn in_verify(&self) -> (i64, i64, String) {
        sqlx::query("UPDATE products SET required_checks = 'ci'")
            .execute(&self.m.app.pool)
            .await
            .unwrap();
        self.m.issue("broken").await;
        let (pull, sha) = self.m.pull("fix", "").await;
        self.deliver("issues", &about_issue(1)).await;
        self.deliver("pull_request", &about_pull(pull.number)).await;
        assert_eq!(self.tick().await.jobs, 2);
        let record = self.briefed(1).await;
        let built = json!({ "runId": "2", "patchId": "p1", "headSha": sha, "pr": pull.number });
        self.m.append(record, "build.submitted", built).await;
        let review = json!({ "runId": "9", "patchId": "p1", "headSha": sha, "findings": 0 });
        self.m.append(record, "review.submitted", review).await;
        self.m.app.state.engine.advance(record).await.unwrap();
        assert_eq!(self.at(record).await.0, "verify");
        (record, pull.number, sha)
    }

    async fn count(&self, record: i64, kind: &str) -> usize {
        let types = self.m.event_types(record).await;
        types.iter().filter(|found| *found == kind).count()
    }

    /// Stage and who the Ticket waits on.
    async fn at(&self, record: i64) -> (String, String) {
        sqlx::query_as("SELECT stage, waiting_on FROM records WHERE id = $1")
            .bind(record)
            .fetch_one(&self.m.app.pool)
            .await
            .unwrap()
    }

    /// Stage, role and status of every run of the Workspace, oldest first.
    async fn runs(&self) -> Vec<(String, String, String)> {
        sqlx::query_as("SELECT stage, role, status FROM stage_runs ORDER BY id")
            .fetch_all(&self.m.app.pool)
            .await
            .unwrap()
    }

    /// The bodies of the comments on issue `number`: on the forge, and as the Mirror holds them.
    async fn comments(&self, number: i64) -> (Vec<String>, Vec<String>) {
        let forge = self.m.forge();
        let on_forge = forge.list_issue_comments(REPO, number, None).await;
        let mirrored = sqlx::query_scalar(
            "SELECT c.body FROM mirror_comments c JOIN mirror_items i ON i.id = c.item_id
             WHERE i.number = $1 ORDER BY c.id",
        )
        .bind(number)
        .fetch_all(&self.m.app.pool)
        .await
        .unwrap();
        let on_forge = on_forge.unwrap().into_iter().map(|c| c.body).collect();
        (on_forge, mirrored)
    }

    async fn labels(&self, number: i64) -> Vec<String> {
        let forge = self.m.forge();
        forge.get_issue(REPO, number).await.unwrap().labels
    }
}

fn run(stage: &str, role: &str, status: &str) -> (String, String, String) {
    (stage.to_owned(), role.to_owned(), status.to_owned())
}

#[sqlx::test]
async fn a_delivery_for_an_issue_is_stored_by_a_job_with_its_relations_and_reaches_the_tickets(
    pool: PgPool,
) {
    let site = Site::new(pool).await;
    let forge = site.m.forge();
    site.m.issue("broken").await;
    site.m.issue("follow-up").await;
    forge.add_blocked_by(REPO, 2, 1).await.unwrap();

    site.deliver("issues", &about_issue(1)).await;
    site.deliver("issues", &about_issue(2)).await;
    assert_eq!(site.m.numbers(REPO).await, [0; 0]);
    let tick = site.tick().await;

    assert_eq!((tick.jobs, tick.schedules), (2, Vec::new()));
    assert_eq!(site.m.numbers(REPO).await, [1, 2]);
    let relations = site
        .m
        .rows(
            "SELECT to_jsonb(ARRAY[f.number, t.number]) FROM ticket_relations r
             JOIN mirror_items f ON f.id = r.from_item_id JOIN mirror_items t ON t.id = r.to_item_id
             WHERE r.type = 'blocks'",
        )
        .await;
    assert_eq!(relations, [json!([1, 2])]);

    let blocker = site.m.ticket(1).await;
    let blocked = site.briefed(2).await;
    site.m.app.state.engine.advance(blocked).await.unwrap();

    assert_eq!(
        site.at(blocked).await,
        ("build".to_owned(), "nobody".to_owned())
    );
    assert_eq!(site.runs().await, []);
    assert_eq!(site.labels(2).await, ["bauherr:stage:build"]);
    let (on_forge, mirrored) = site.comments(2).await;
    assert_eq!(on_forge.len(), 1);
    assert!(on_forge[0].contains("› **build** ›"), "{on_forge:?}");
    assert_eq!(mirrored, on_forge);

    forge
        .close_issue(REPO, 1, CloseReason::Completed)
        .await
        .unwrap();
    site.deliver("issues", &about_issue(1)).await;
    assert_eq!(site.tick().await.jobs, 1);

    assert_eq!(site.count(blocker, "ticket.closed").await, 1);
    assert_eq!(site.at(blocker).await.1, "nobody");
}

#[sqlx::test]
async fn the_sync_of_the_worker_returns_a_conflicting_ticket_and_rewrites_its_status_on_the_forge(
    pool: PgPool,
) {
    let site = Site::new(pool).await;
    let (record, pull, _) = site.in_verify().await;
    assert_eq!(site.labels(1).await, ["bauherr:stage:verify"]);
    let (before, _) = site.comments(1).await;
    site.m
        .forge()
        .set_mergeable(REPO, pull, Some(false))
        .unwrap();

    site.m.later(TimeDelta::minutes(1));
    let tick = site.tick().await;

    assert!(tick.schedules.contains(&"sync-mirror"));
    assert_eq!(site.count(record, "pull.conflicted").await, 1);
    assert_eq!(
        site.at(record).await,
        ("build".to_owned(), "agents".to_owned())
    );
    assert_eq!(site.runs().await, [run("build", "builder", "queued")]);
    assert_eq!(site.labels(1).await, ["bauherr:stage:build"]);
    let (on_forge, mirrored) = site.comments(1).await;
    assert_eq!(on_forge.len(), 1);
    assert!(before[0].contains("› **verify** ›"), "{before:?}");
    assert!(on_forge[0].contains("› **build** ›"), "{on_forge:?}");
    assert_eq!(mirrored, on_forge);
}

#[sqlx::test]
async fn a_check_result_of_a_pull_request_reaches_the_engine_as_checks_finished(pool: PgPool) {
    let site = Site::new(pool).await;
    let (record, pull, sha) = site.in_verify().await;
    assert_eq!(site.runs().await, []);
    let passed = vec![check("ci", "completed", Some("success"))];
    site.m.forge().set_checks(REPO, &sha, passed);
    let delivery = json!({
        "repository": { "full_name": REPO },
        "check_run": { "pull_requests": [{ "number": pull }] },
    });

    site.deliver("check_run", &delivery).await;
    site.deliver("check_run", &delivery).await;
    assert_eq!(site.tick().await.jobs, 1);

    assert_eq!(site.count(record, "checks.finished").await, 1);
    assert_eq!(site.runs().await, [run("verify", "verifier", "queued")]);
}

#[sqlx::test]
async fn a_tick_of_the_worker_expires_runs_and_syncs_the_mirror(pool: PgPool) {
    let site = Site::new(pool).await;
    site.m.issue("broken").await;
    let record = site.m.ticket(1).await;
    site.m.app.state.engine.advance(record).await.unwrap();
    let input = ClaimInput {
        workspace: site.m.world.workspace,
        role: Role::Builder,
        by: "x",
        now: site.m.app.clock.now(),
        executor: None,
        client_session: None,
    };
    claim(&site.m.app.pool, &input).await.unwrap().unwrap();
    assert_eq!(site.tick().await.schedules, [""; 0]);

    site.m.later(TimeDelta::minutes(31));
    let tick = site.tick().await;

    for name in ["expire-runs", "sync-mirror"] {
        assert!(tick.schedules.contains(&name), "{name}");
    }
    let failed = site
        .m
        .rows(
            "SELECT to_jsonb(name) FROM schedules
             WHERE name IN ('expire-runs', 'sync-mirror') AND last_error IS NOT NULL",
        )
        .await;
    assert_eq!(failed, [Value::Null; 0]);
    assert_eq!(
        site.runs().await,
        [
            run("intake", "builder", "expired"),
            run("intake", "builder", "queued")
        ]
    );
    assert_eq!(site.count(record, "run.expired").await, 1);
    assert_eq!(site.m.numbers(REPO).await, [1]);
}

#[sqlx::test]
async fn me_counts_what_waits_on_the_owner_and_the_runs_no_agent_takes(pool: PgPool) {
    let site = Site::new(pool).await;
    let app = &site.m.app;
    let (member, bauherr) = app.signed_in("b@example.com", "bauherr").await;
    membership(&app.pool, member, site.m.world.workspace, "workspace").await;
    site.m.issue("broken").await;
    let record = site.m.ticket(1).await;
    assert_eq!(
        app.get_as(&bauherr, "/api/me").await.json()["waitingOnYou"],
        0
    );

    app.state.engine.advance(record).await.unwrap();

    let me = app.get_as(&bauherr, "/api/me").await.json();
    assert_eq!(me["waitingOnYou"], 1);
    assert_eq!(
        me["holds"],
        json!([{
            "kind": "no-agent-connected",
            "role": "builder",
            "queued": 1,
            "byStage": [{ "stage": "intake", "queued": 1 }],
        }])
    );
}

#[sqlx::test]
async fn the_hook_route_refuses_what_is_too_long_or_not_signed_for_its_connection(pool: PgPool) {
    let site = Site::new(pool).await;
    let own = site.m.world.connection.to_string();
    let body = about_issue(1).to_string().into_bytes();
    let signed = sign(&body);
    let long = vec![b' '; MAX_BODY_BYTES + 1];

    assert_eq!(
        site.post(&own, &sign(&long), long).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let cases = [
        (own.as_str(), "sha256=00", "a wrong signature"),
        ("99999", signed.as_str(), "an unknown Connection"),
        ("0", signed.as_str(), "no Connection number"),
        ("1e0", signed.as_str(), "no whole number"),
        ("main", signed.as_str(), "a name"),
    ];
    for (connection, signature, case) in cases {
        let status = site.post(connection, signature, body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{case}");
    }
    assert_eq!(site.post(&own, &signed, body).await, StatusCode::ACCEPTED);
    let queued = site.m.rows("SELECT to_jsonb(kind) FROM jobs").await;
    assert_eq!(queued, [json!("mirror-item")]);
}

#[sqlx::test]
async fn the_hook_route_takes_a_delivery_longer_than_other_routes_take(pool: PgPool) {
    let site = Site::new(pool).await;
    let own = site.m.world.connection.to_string();
    let mut body = about_issue(1).to_string().into_bytes();
    body.resize(1024 * 1024 + 1, b' ');
    let longest = {
        let mut longest = body.clone();
        longest.resize(MAX_BODY_BYTES, b' ');
        longest
    };

    for body in [body, longest] {
        let status = site.post(&own, &sign(&body), body).await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let queued = site.m.rows("SELECT to_jsonb(kind) FROM jobs").await;
    assert_eq!(queued, [json!("mirror-item")]);
}
