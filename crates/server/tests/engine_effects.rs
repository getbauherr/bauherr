#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod engine_support;
mod writer_support;

use std::sync::Arc;

use bauherr_core::events::CloseReason;
use bauherr_core::stages::Effect;
use bauherr_core::text::disclosure::DISCLOSURE;
use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeRead, ForgeWrite, IssueState};
use bauherr_server::engine::Unwired;
use chrono::TimeDelta;
use common::REPO;
use engine_support::{BUILDER, Rig, Wiring, brief, intake};
use serde_json::{Value, json};
use sqlx::PgPool;
use writer_support::{failing, github};

const NONE: [&str; 0] = [];

struct Bed {
    rig: Rig,
    id: i64,
    number: i64,
}

impl Bed {
    async fn new(pool: PgPool) -> Self {
        let rig = Rig::with(pool, Wiring::Writer, Arc::new(Unwired)).await;
        let id = rig.record().await;
        let number = rig.bench.app.forge.issues(REPO).last().unwrap().number;
        Self { rig, id, number }
    }

    async fn run(&self, effects: &[Effect]) {
        self.rig.engine.run_effects(self.id, effects).await.unwrap();
    }

    async fn comments(&self, number: i64) -> Vec<String> {
        let forge = &self.rig.bench.app.forge;
        let comments = forge.list_issue_comments(REPO, number, None).await;
        comments.unwrap().into_iter().map(|c| c.body).collect()
    }

    async fn state(&self) -> IssueState {
        let forge = &self.rig.bench.app.forge;
        forge.get_issue(REPO, self.number).await.unwrap().state
    }

    async fn writes(&self, id: i64) -> Vec<&'static str> {
        self.rig.bench.write_events(id).await
    }

    async fn deferred(&self) -> Vec<Value> {
        let events = self.rig.bench.events(self.id).await;
        let all = events
            .iter()
            .map(|event| serde_json::to_value(event).unwrap());
        all.filter(|event| event["type"] == "forge.write.deferred")
            .map(|event| event["data"].clone())
            .collect()
    }

    fn calls(&self, op: Op) -> usize {
        let calls = self.rig.bench.app.forge.calls();
        calls.iter().filter(|call| call.op == op).count()
    }

    fn outage(&self, op: Op) {
        let down = github("POST", 502, "Bad Gateway");
        self.rig.bench.app.forge.fail(failing(op, down, None));
    }

    fn later(&self) {
        self.rig.bench.app.clock.advance(TimeDelta::minutes(3));
    }
}

fn question(body: &str) -> Effect {
    Effect::Question {
        body: body.to_owned(),
    }
}

const fn close(reason: CloseReason) -> Effect {
    Effect::Close { reason }
}

#[sqlx::test]
async fn effects_post_a_question_edit_the_status_comment_in_place_and_close(pool: PgPool) {
    let bed = Bed::new(pool).await;
    bed.run(&[question("1. Which browser?")]).await;
    assert_eq!(
        bed.comments(bed.number).await,
        [format!("{DISCLOSURE}\n\n1. Which browser?")]
    );

    bed.run(&[Effect::Status]).await;
    bed.run(&[Effect::Status]).await;
    let bodies = bed.comments(bed.number).await;
    assert_eq!(bodies.len(), 2);
    assert!(
        bodies[1].contains("**Stage:** **intake** › brief"),
        "{}",
        bodies[1]
    );
    let labels = bed.rig.bench.app.forge.get_issue(REPO, bed.number).await;
    assert!(
        labels
            .unwrap()
            .labels
            .contains(&"bauherr:stage:intake".to_owned())
    );

    bed.run(&[close(CloseReason::NotPlanned)]).await;
    assert_eq!(bed.state().await, IssueState::Closed);
}

#[sqlx::test]
async fn an_observing_product_keeps_question_and_close_as_drafts_and_refuses_the_status(
    pool: PgPool,
) {
    let bed = Bed::new(pool).await;
    bed.rig.bench.set_product_state("observing").await;
    let effects = [
        question("why?"),
        close(CloseReason::NotPlanned),
        Effect::Status,
    ];
    bed.run(&effects).await;

    assert_eq!(
        bed.writes(bed.id).await,
        [
            "forge.write.deferred",
            "forge.write.deferred",
            "forge.write.failed"
        ]
    );
    let target = json!({ "repo": REPO, "number": bed.number });
    assert_eq!(
        bed.deferred().await,
        [
            json!({ "kind": "question", "target": target, "body": "why?" }),
            json!({ "kind": "close", "target": target, "reason": "not_planned" }),
        ]
    );
    assert_eq!(bed.comments(bed.number).await, NONE);
}

#[sqlx::test]
async fn a_write_the_forge_refuses_fails_nobody_and_is_not_kept(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let empty = github("POST", 422, "the body is empty");
    let fail = failing(Op::CommentOnIssue, empty, None);
    bed.rig.bench.app.forge.fail(fail);
    bed.run(&[question("why?")]).await;
    assert_eq!(
        bed.writes(bed.id).await,
        ["forge.write.started", "forge.write.failed"]
    );
}

#[sqlx::test]
async fn effects_do_nothing_without_a_writer_or_a_mirrored_issue(pool: PgPool) {
    let bare = Rig::new(pool).await;
    let id = bare.record().await;
    bare.engine
        .run_effects(id, &[Effect::Status])
        .await
        .unwrap();
    assert_eq!(bare.bench.write_events(id).await, NONE);

    let wired = Rig::build(bare.bench, Wiring::Writer, Arc::new(Unwired), None);
    let unmirrored = wired.bench.record(99).await.id;
    let status = [Effect::Status];
    wired.engine.run_effects(unmirrored, &status).await.unwrap();
    assert_eq!(wired.bench.write_events(unmirrored).await, NONE);
    assert!(
        wired
            .bench
            .app
            .forge
            .calls()
            .iter()
            .all(|call| call.op != Op::CommentOnIssue)
    );
}

#[sqlx::test]
async fn switching_the_product_on_sends_each_draft_once(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let (rig, product) = (&bed.rig, bed.rig.bench.world.product);
    rig.bench.set_product_state("observing").await;
    rig.engine.advance(bed.id).await.unwrap();
    let duplicate = json!({
        "outcome": "duplicate", "type": "bug", "reason": "same as the other one", "duplicateOf": 2,
    });
    rig.accepted(bed.id, BUILDER, &duplicate).await;
    assert_eq!(bed.comments(bed.number).await, NONE);
    assert_eq!(bed.state().await, IssueState::Open);

    rig.bench.set_product_state("active").await;
    rig.engine.send_deferred(product).await.unwrap();
    rig.engine.send_deferred(product).await.unwrap();
    rig.bench.set_product_state("observing").await;
    rig.bench.set_product_state("active").await;
    rig.engine.send_deferred(product).await.unwrap();

    assert_eq!(
        bed.comments(bed.number).await,
        [format!(
            "{DISCLOSURE}\n\nClosing as duplicate of #2: same as the other one"
        )]
    );
    assert_eq!(bed.state().await, IssueState::Closed);
    let events = rig.bench.events(bed.id).await;
    let done = events
        .iter()
        .map(|event| serde_json::to_value(event).unwrap())
        .filter(|event| event["type"] == "forge.write.done");
    let mut kinds: Vec<String> = done
        .map(|event| event["data"]["kind"].as_str().unwrap().to_owned())
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["close", "question"]);
}

#[sqlx::test]
async fn a_product_that_does_not_close_issues_sends_only_the_reason(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let rig = &bed.rig;
    rig.set_product("UPDATE products SET state = 'observing', auto_close = false WHERE id = $1")
        .await;
    bed.run(&[
        question("Closing as duplicate"),
        close(CloseReason::NotPlanned),
    ])
    .await;
    rig.bench.set_product_state("active").await;
    rig.engine
        .send_deferred(rig.bench.world.product)
        .await
        .unwrap();
    assert_eq!(bed.comments(bed.number).await.len(), 1);
    assert_eq!(bed.state().await, IssueState::Open);
}

#[sqlx::test]
async fn a_draft_that_fails_is_retried_alone_while_the_others_went_out(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let (rig, product) = (&bed.rig, bed.rig.bench.world.product);
    let other = rig.record().await;
    rig.bench.set_product_state("observing").await;
    for id in [bed.id, other] {
        let why = [question(&format!("why {id}?"))];
        rig.engine.run_effects(id, &why).await.unwrap();
    }
    rig.bench.set_product_state("active").await;
    let mut down = failing(Op::CommentOnIssue, github("POST", 422, "refused"), None);
    down.number = Some(bed.number);
    rig.bench.app.forge.fail(down);

    rig.engine.send_deferred(product).await.unwrap();
    assert_eq!(bed.comments(bed.number).await, NONE);
    assert_eq!(bed.comments(bed.number + 1).await.len(), 1);
    assert_eq!(
        bed.writes(bed.id).await,
        [
            "forge.write.deferred",
            "forge.write.started",
            "forge.write.failed"
        ]
    );

    rig.bench.app.forge.clear_failures();
    rig.engine.send_deferred(product).await.unwrap();
    rig.engine.send_deferred(product).await.unwrap();
    assert_eq!(bed.comments(bed.number).await.len(), 1);
    assert_eq!(bed.comments(bed.number + 1).await.len(), 1);
}

#[sqlx::test]
async fn an_outage_keeps_the_question_once_and_sends_it_once_after_the_hold(pool: PgPool) {
    let bed = Bed::new(pool).await;
    bed.outage(Op::CommentOnIssue);
    bed.run(&[question("why?")]).await;
    bed.run(&[question("why?")]).await;
    assert_eq!(
        bed.deferred().await,
        [json!({
            "kind": "question",
            "target": { "repo": REPO, "number": bed.number },
            "body": "why?",
            "held": true,
        })]
    );

    let calls = bed.calls(Op::CommentOnIssue);
    bed.rig.engine.send_held().await.unwrap();
    assert_eq!(
        bed.calls(Op::CommentOnIssue),
        calls,
        "the Connection is still held"
    );

    bed.rig.bench.app.forge.clear_failures();
    bed.later();
    bed.rig.engine.send_held().await.unwrap();
    bed.rig.engine.send_held().await.unwrap();
    assert_eq!(bed.comments(bed.number).await.len(), 1);
    assert_eq!(
        bed.writes(bed.id).await.last().unwrap(),
        &"forge.write.done"
    );
}

#[sqlx::test]
async fn a_held_connection_defers_the_status_comment_without_calling_the_forge(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let until = bed.rig.bench.app.state.clock.now() + TimeDelta::minutes(1);
    sqlx::query("UPDATE connections SET forge_limits = $1")
        .bind(json!({ "pausedUntil": until, "pauseReason": "outage" }))
        .execute(bed.rig.pool())
        .await
        .unwrap();

    bed.run(&[Effect::Status, Effect::Status]).await;
    assert_eq!(bed.calls(Op::CommentOnIssue), 0);
    assert_eq!(bed.writes(bed.id).await, ["forge.write.deferred"]);

    bed.later();
    bed.rig.engine.send_held().await.unwrap();
    assert_eq!(bed.calls(Op::CommentOnIssue), 1);
}

async fn ends_in_the_last_state(pool: PgPool, reopen_first: bool) {
    let bed = Bed::new(pool).await;
    let forge = &bed.rig.bench.app.forge;
    if reopen_first {
        let done = bauherr_forge::CloseReason::Completed;
        forge.close_issue(REPO, bed.number, done).await.unwrap();
        bed.rig.bench.sync().await;
    }
    bed.outage(Op::CloseIssue);
    bed.outage(Op::ReopenIssue);
    let (first, second) = if reopen_first {
        (Effect::Reopen, close(CloseReason::Completed))
    } else {
        (close(CloseReason::Completed), Effect::Reopen)
    };
    bed.run(std::slice::from_ref(&first)).await;
    bed.run(&[second]).await;
    bed.run(&[first]).await;
    forge.clear_failures();

    bed.later();
    bed.rig.engine.send_held().await.unwrap();
    bed.rig.engine.send_held().await.unwrap();
    let last = if reopen_first {
        IssueState::Open
    } else {
        IssueState::Closed
    };
    assert_eq!(bed.state().await, last);
}

#[sqlx::test]
async fn an_approved_brief_writes_its_status_on_every_stage_change(pool: PgPool) {
    let bed = Bed::new(pool).await;
    let rig = &bed.rig;
    rig.engine.advance(bed.id).await.unwrap();
    rig.accepted(bed.id, BUILDER, &intake()).await;
    assert_eq!(
        bed.comments(bed.number).await,
        NONE,
        "no status before the Brief is approved"
    );
    rig.accepted(bed.id, BUILDER, &brief(false)).await;

    let bodies = bed.comments(bed.number).await;
    assert_eq!(bodies.len(), 1);
    let (body, changed) = bodies[0].rsplit_once("\n\n").unwrap();
    assert!(changed.starts_with("**Last change:** 20"), "{changed}");
    insta::assert_snapshot!(body);
    let issue = rig.bench.app.forge.get_issue(REPO, bed.number).await;
    assert!(
        issue
            .unwrap()
            .labels
            .contains(&"bauherr:stage:build".to_owned())
    );
}

#[sqlx::test]
async fn close_reopen_close_kept_through_an_outage_ends_closed(pool: PgPool) {
    ends_in_the_last_state(pool, false).await;
}

#[sqlx::test]
async fn reopen_close_reopen_kept_through_an_outage_ends_open(pool: PgPool) {
    ends_in_the_last_state(pool, true).await;
}

#[sqlx::test]
async fn nothing_goes_out_while_the_product_still_observes(pool: PgPool) {
    let bed = Bed::new(pool).await;
    bed.rig.bench.set_product_state("observing").await;
    bed.run(&[question("why?")]).await;
    let product = bed.rig.bench.world.product;
    bed.rig.engine.send_deferred(product).await.unwrap();
    assert_eq!(bed.comments(bed.number).await, NONE);
}
