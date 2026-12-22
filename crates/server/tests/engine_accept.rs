#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;

use async_trait::async_trait;
use bauherr_core::events::{Actor, AppEvent};
use bauherr_core::lifecycle::auto_accept::History;
use bauherr_core::state::Checks;
use bauherr_forge::ForgeWrite;
use bauherr_server::engine::{Check, Outside, SubmitResult};
use bauherr_server::store::events::read_events;
use chrono::{DateTime, Utc};
use common::REPO;
use engine_support::{Pull, REVIEWER, Rig, VERIFIER, Wiring, refusal, review, verify};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[sqlx::test]
async fn a_result_waits_for_its_parts_and_cannot_be_accepted_before_them(pool: PgPool) {
    let rig = Rig::new(pool).await;
    let id = rig.to_result().await;
    let forge = &rig.bench.app.forge;
    rig.bench.issues(&["a part"]).await;
    let part = forge.issues(REPO).last().unwrap().number;
    forge.add_sub_issue(REPO, 1, part).await.unwrap();
    rig.bench.sync().await;

    assert_eq!(
        refusal(rig.answer(id, "result", "accept").await),
        format!(
            "InvalidDecision: The parts #{part} are not Done or closed yet: accept this Result after they are."
        )
    );
    rig.engine.advance(id).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!((view.waiting_on, view.card.is_none()), ("nobody", true));
    assert!(view.parked.unwrap().contains(&format!("#{part}")));

    let done = bauherr_forge::CloseReason::Completed;
    forge.close_issue(REPO, part, done).await.unwrap();
    rig.bench.sync().await;
    rig.engine.advance(id).await.unwrap();
    let view = rig.view(id).await;
    assert_eq!(
        (view.at().2.as_deref(), view.parked),
        (Some("result:result"), None)
    );
    rig.answer(id, "result", "accept").await.unwrap();
    assert_eq!(rig.view(id).await.stage, "done");
}

struct Trusted {
    history: History,
}

#[async_trait]
impl Outside for Trusted {
    fn checks_state(&self, _checks: &[Check], _required: &[String]) -> Checks {
        Checks::Passed
    }

    async fn send_back_history(
        &self,
        _conn: &mut PgConnection,
        _workspace: i64,
        _product: i64,
        _now: DateTime<Utc>,
        _days: i64,
    ) -> sqlx::Result<History> {
        Ok(self.history)
    }
}

async fn checked(rig: &Rig) -> (i64, Pull) {
    let (id, pull) = rig.to_verify().await;
    rig.accepted(id, REVIEWER, &review(&pull, "p1")).await;
    let finished = AppEvent::ChecksFinished {
        patch_id: "p1".to_owned(),
        passed: true,
    };
    rig.append(id, finished).await;
    rig.engine.advance(id).await.unwrap();
    (id, pull)
}

async fn pass(rig: &Rig, id: i64, pull: &Pull) {
    let proofs = rig.proofs(id).await;
    let verdict = verify(pull, "p1", &proofs, true);
    let taken = rig.work(id, VERIFIER, &verdict).await;
    assert_eq!(taken, SubmitResult::Accepted);
}

async fn trusting(pool: PgPool, sent_back: i64) -> Rig {
    let history = History {
        done: 10,
        sent_back,
    };
    let rig = Rig::with(pool, Wiring::Bare, Arc::new(Trusted { history })).await;
    rig.set_product(
        "UPDATE products SET auto_accept = true, auto_accept_max_send_back = 10, required_checks = 'ci'
         WHERE id = $1",
    )
    .await;
    rig
}

#[sqlx::test]
async fn the_factory_accepts_a_low_risk_result_under_its_own_name(pool: PgPool) {
    let rig = trusting(pool, 1).await;
    let (id, pull) = checked(&rig).await;
    pass(&rig, id, &pull).await;

    let view = rig.view(id).await;
    assert_eq!(
        (view.stage, view.waiting_on, view.card),
        ("done", "nobody", None)
    );
    let events = read_events(rig.pool(), id).await.unwrap();
    let accepted = events.last().unwrap();
    assert_eq!(
        (accepted.actor, accepted.actor_id.as_deref()),
        (Actor::Factory, Some("auto-accept"))
    );
    assert_eq!(
        serde_json::to_value(&accepted.event).unwrap(),
        json!({ "type": "result.accepted", "data": { "auto": {
            "door": "two-way", "criteriaMet": 3, "criteriaTotal": 3, "checks": "passed",
            "sendBackPercent": 10, "maxSendBackPercent": 10,
        } } })
    );
    assert!(events.iter().all(|stored| stored.actor != Actor::Owner));
}

#[sqlx::test]
async fn a_result_above_the_send_back_threshold_goes_to_the_owner(pool: PgPool) {
    let rig = trusting(pool, 2).await;
    let (id, pull) = checked(&rig).await;
    pass(&rig, id, &pull).await;
    let view = rig.view(id).await;
    assert_eq!(view.at().2.as_deref(), Some("result:result"));
    assert_eq!(view.count("result.accepted"), 0);

    rig.answer(id, "result", "accept").await.unwrap();
    let events = read_events(rig.pool(), id).await.unwrap();
    let accepted = events.last().unwrap();
    assert_eq!(accepted.actor, Actor::Owner);
    assert_eq!(accepted.event, AppEvent::ResultAccepted { auto: None });
}

#[sqlx::test]
async fn a_ticket_labelled_as_needing_the_owner_is_never_accepted_by_the_factory(pool: PgPool) {
    let rig = trusting(pool, 0).await;
    let (id, pull) = checked(&rig).await;
    let label = ["bauherr:needs-owner".to_owned()];
    let forge = &rig.bench.app.forge;
    forge.add_labels(REPO, 1, &label).await.unwrap();
    rig.bench.sync().await;
    pass(&rig, id, &pull).await;
    assert_eq!(rig.view(id).await.at().2.as_deref(), Some("result:result"));
}
