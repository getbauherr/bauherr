//! A small realistic world for the view tests: two Workspaces, Products, Tickets in several stages with
//! events, runs with steps and costs, mirror items, relations, sessions, attachments.
//!
//! Use from a test file with `mod common; mod views_support;`. Times are minutes before `common::NOW`.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::{self, NOW, REPO, World, at};

pub const HOUR: i64 = 60;
pub const DAY: i64 = 24 * HOUR;

/// `minutes` before `NOW`.
pub fn ago(minutes: i64) -> DateTime<Utc> {
    at(NOW) - TimeDelta::minutes(minutes)
}

/// An event of a Ticket: minutes before now, type, actor, data.
pub type Ev = (i64, &'static str, &'static str, Value);

pub fn ev(minutes_ago: i64, kind: &'static str) -> Ev {
    (minutes_ago, kind, "factory", json!({}))
}

pub fn ev_with(minutes_ago: i64, kind: &'static str, data: Value) -> Ev {
    (minutes_ago, kind, "factory", data)
}

pub(crate) const PATCH: &str = "p1";
pub(crate) const HEAD: &str = "abc123";

/// The events of a Ticket that went the whole way to `result.accepted`, the last one `done_ago` minutes ago,
/// the first 200 minutes before that.
pub fn happy_path(done_ago: i64) -> Vec<Ev> {
    let at = |after_start: i64| done_ago + 200 - after_start;
    vec![
        ev(at(6), "intake.accepted"),
        ev_with(at(20), "brief.submitted", json!({ "runId": "2" })),
        ev_with(at(50), "brief.approved", json!({ "by": "owner" })),
        ev_with(
            at(115),
            "build.submitted",
            json!({ "runId": "3", "patchId": PATCH, "headSha": HEAD, "pr": 50 }),
        ),
        ev_with(
            at(126),
            "review.submitted",
            json!({ "runId": "4", "patchId": PATCH, "headSha": HEAD, "findings": 0 }),
        ),
        ev_with(
            at(136),
            "checks.finished",
            json!({ "patchId": PATCH, "passed": true }),
        ),
        ev_with(
            at(147),
            "verify.passed",
            json!({ "runId": "5", "patchId": PATCH, "headSha": HEAD }),
        ),
        ev_with(at(148), "ship.merged", json!({ "sha": "m1" })),
        ev(done_ago, "result.accepted"),
    ]
}

/// A Ticket to insert. Defaults: Product and repository of the world, created a day ago.
pub struct Spec {
    pub number: i32,
    pub stage: &'static str,
    pub waiting_on: &'static str,
    pub product: Option<i64>,
    pub repo: &'static str,
    pub forge: &'static str,
    pub parked: Option<&'static str>,
    pub card: Option<Value>,
    pub rank: f64,
    pub kind: &'static str,
    pub reporter: &'static str,
    pub criteria: Vec<(&'static str, &'static str)>,
    pub plan: Vec<&'static str>,
    pub adopted_pr: Option<i64>,
    pub created_ago: i64,
    pub events: Vec<Ev>,
}

impl Spec {
    pub fn new(number: i32, stage: &'static str, waiting_on: &'static str) -> Self {
        Self {
            number,
            stage,
            waiting_on,
            product: None,
            repo: REPO,
            forge: "github",
            parked: None,
            card: None,
            rank: f64::from(number),
            kind: "bug",
            reporter: "rita",
            criteria: Vec::new(),
            plan: Vec::new(),
            adopted_pr: None,
            created_ago: DAY,
            events: Vec::new(),
        }
    }

    #[must_use]
    pub fn events(self, events: Vec<Ev>) -> Self {
        Self { events, ..self }
    }

    #[must_use]
    pub fn card(self, card: Value) -> Self {
        Self {
            card: Some(card),
            ..self
        }
    }

    #[must_use]
    pub fn parked(self, reason: &'static str) -> Self {
        Self {
            parked: Some(reason),
            ..self
        }
    }

    #[must_use]
    pub fn criteria(self, criteria: Vec<(&'static str, &'static str)>) -> Self {
        Self { criteria, ..self }
    }

    #[must_use]
    pub fn plan(self, plan: Vec<&'static str>) -> Self {
        Self { plan, ..self }
    }

    #[must_use]
    pub fn product(self, product: i64, repo: &'static str) -> Self {
        Self {
            product: Some(product),
            repo,
            ..self
        }
    }

    #[must_use]
    pub fn gitlab(self) -> Self {
        Self {
            forge: "gitlab",
            ..self
        }
    }

    #[must_use]
    pub fn adopted(self, pr: i64) -> Self {
        Self {
            adopted_pr: Some(pr),
            ..self
        }
    }

    #[must_use]
    pub fn created(self, minutes_ago: i64) -> Self {
        Self {
            created_ago: minutes_ago,
            ..self
        }
    }

    fn data(&self) -> Value {
        let source = bauherr_core::record::schema::RecordSource {
            forge: bauherr_core::record::schema::SourceForge::from_word(self.forge).unwrap(),
            repo: self.repo.to_owned(),
            number: i64::from(self.number),
            reporter: self.reporter.to_owned(),
            reporter_role: None,
            external: false,
            backlog: false,
            adopted: self
                .adopted_pr
                .map(|pr| bauherr_core::record::schema::Adopted { pr }),
            readiness: None,
            alert: None,
        };
        let kind = bauherr_core::record::schema::RecordType::from_word(self.kind).unwrap();
        let mut data =
            serde_json::to_value(bauherr_core::record::schema::empty_record(source, kind)).unwrap();
        data["goal"] = json!(format!("Goal of ticket {}", self.number));
        data["criteria"] = self
            .criteria
            .iter()
            .map(|(id, status)| {
                json!({
                    "id": id, "text": format!("Criterion {id}"),
                    "verify": { "kind": "manual", "how": "Look at it." },
                    "status": status, "proof": []
                })
            })
            .collect();
        data["plan"] = json!({ "steps": self.plan });
        data
    }
}

/// Inserts the Ticket of `spec` in the Workspace of `world`; `updated_at` is its last event.
pub async fn record(pool: &PgPool, world: &World, spec: Spec) -> i64 {
    let updated = spec
        .events
        .iter()
        .map(|(minutes, ..)| ago(*minutes))
        .max()
        .unwrap_or_else(|| ago(spec.created_ago));
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO records (workspace_id, product_id, source_forge, source_repo, source_number, stage, \
           waiting_on, rank, card, parked, data, created_at, updated_at) \
         VALUES ($1, $2, $13, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind(world.workspace)
    .bind(spec.product.unwrap_or(world.product))
    .bind(spec.repo)
    .bind(spec.number)
    .bind(spec.stage)
    .bind(spec.waiting_on)
    .bind(spec.rank)
    .bind(&spec.card)
    .bind(spec.parked)
    .bind(spec.data())
    .bind(ago(spec.created_ago))
    .bind(updated)
    .bind(spec.forge)
    .fetch_one(pool)
    .await
    .unwrap();
    for (minutes, kind, actor, data) in &spec.events {
        common::event(pool, world.workspace, id, ago(*minutes), kind, actor, data).await;
    }
    id
}

mod fixtures;
mod world;

pub use fixtures::{Item, PNG, RunSpec, agent_session, attachment, mirror_item, relation, run};
#[allow(unused_imports)]
pub use world::{Seeded, Tickets, seed};
