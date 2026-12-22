#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod engine_support;
mod intake_support;
mod writer_support;

use bauherr_core::events::{AppEvent, Target, WriteKind};
use bauherr_core::intake::REMINDER;
use bauherr_forge::ForgeRead;
use bauherr_server::intake::remind_reporters;
use chrono::TimeDelta;
use common::REPO;
use engine_support::BUILDER;
use intake_support::{Setup, now};
use serde_json::json;
use sqlx::PgPool;

fn needs_info() -> serde_json::Value {
    json!({
        "outcome": "needs-info",
        "type": "bug",
        "reason": "unclear",
        "questions": [{ "text": "What happened?", "suggested": "It crashed" }],
    })
}

/// A ticket whose questions went to the reporter at `now()`.
async fn asked(setup: &Setup) -> i64 {
    let id = setup.rig.fresh().await;
    setup.rig.accepted(id, BUILDER, &needs_info()).await;
    stamp(setup, id, 0).await;
    id
}

/// Dates the events of the record `id` at `now()` (those with an id above `after`).
async fn stamp(setup: &Setup, id: i64, after: i64) {
    sqlx::query("UPDATE events SET created_at = $1 WHERE record_id = $2 AND id > $3")
        .bind(now())
        .bind(id)
        .bind(after)
        .execute(setup.pool())
        .await
        .unwrap();
}

async fn remind(setup: &Setup, later: TimeDelta) {
    remind_reporters(
        setup.pool(),
        &setup.rig.engine,
        Some(&setup.rig.bench.writer),
        now() + later,
    )
    .await
    .unwrap();
}

async fn reminders(setup: &Setup) -> usize {
    let comments = setup
        .rig
        .bench
        .app
        .forge
        .list_issue_comments(REPO, 1, None)
        .await
        .unwrap();
    comments
        .iter()
        .filter(|comment| comment.body.contains(REMINDER))
        .count()
}

async fn types(setup: &Setup, id: i64) -> Vec<&'static str> {
    setup.types(id).await
}

#[sqlx::test]
async fn a_quiet_reporter_is_left_alone_for_a_week(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    assert_eq!(setup.rig.view(id).await.waiting_on, "reporter");
    remind(&setup, TimeDelta::days(6) + TimeDelta::hours(23)).await;
    assert_eq!(
        types(&setup, id)
            .await
            .iter()
            .filter(|t| t.starts_with("reporter."))
            .count(),
        0
    );
    assert_eq!(reminders(&setup).await, 0);
}

#[sqlx::test]
async fn the_reporter_is_reminded_once_after_seven_days(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    remind(&setup, TimeDelta::days(7)).await;
    remind(&setup, TimeDelta::days(8)).await;
    let kinds = types(&setup, id).await;
    assert_eq!(
        kinds.iter().filter(|t| **t == "reporter.reminded").count(),
        1
    );
    assert_eq!(reminders(&setup).await, 1);
    assert_eq!(setup.rig.view(id).await.waiting_on, "reporter");
}

#[sqlx::test]
async fn the_next_round_of_questions_is_reminded_again(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    remind(&setup, TimeDelta::days(7)).await;
    let last: i64 = sqlx::query_scalar("SELECT max(id) FROM events WHERE record_id = $1")
        .bind(id)
        .fetch_one(setup.pool())
        .await
        .unwrap();
    setup
        .rig
        .append(id, AppEvent::IntakeAsked { round: 2 })
        .await;
    let target = Target {
        repo: REPO.to_owned(),
        number: 1,
    };
    let done = AppEvent::ForgeWriteDone {
        kind: WriteKind::Question,
        target,
    };
    setup.rig.append(id, done).await;
    stamp(&setup, id, last).await;
    remind(&setup, TimeDelta::days(7)).await;
    let reminded = types(&setup, id)
        .await
        .iter()
        .filter(|kind| **kind == "reporter.reminded")
        .count();
    assert_eq!(reminded, 2);
    assert_eq!(reminders(&setup).await, 2);
}

#[sqlx::test]
async fn after_three_weeks_silence_moves_the_ticket_on(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    remind(&setup, TimeDelta::days(21)).await;
    let kinds = types(&setup, id).await;
    assert_eq!(kinds.iter().filter(|t| **t == "reporter.silent").count(), 1);
    assert_eq!(
        kinds.iter().filter(|t| **t == "reporter.reminded").count(),
        0
    );
    assert_eq!(reminders(&setup).await, 0);
    assert_ne!(setup.rig.view(id).await.waiting_on, "reporter");
}

#[sqlx::test]
async fn the_days_are_a_setting_of_the_product(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup
        .set_product(
            "UPDATE products SET reporter_remind_days = 2, reporter_silent_days = 4 WHERE id = $1",
        )
        .await;
    let id = asked(&setup).await;
    remind(&setup, TimeDelta::days(2)).await;
    assert_eq!(reminders(&setup).await, 1);
    remind(&setup, TimeDelta::days(4)).await;
    assert_eq!(
        types(&setup, id)
            .await
            .iter()
            .filter(|t| **t == "reporter.silent")
            .count(),
        1
    );
}

#[sqlx::test]
async fn a_ticket_that_waits_for_nobody_is_not_reminded(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = setup.rig.fresh().await;
    stamp(&setup, id, 0).await;
    remind(&setup, TimeDelta::days(30)).await;
    assert_eq!(
        types(&setup, id)
            .await
            .iter()
            .filter(|t| t.starts_with("reporter."))
            .count(),
        0
    );
}

#[sqlx::test]
async fn a_product_that_only_observes_records_the_reminder_but_writes_nothing(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    setup
        .set_product("UPDATE products SET state = 'observing' WHERE id = $1")
        .await;
    remind(&setup, TimeDelta::days(8)).await;
    assert_eq!(
        types(&setup, id)
            .await
            .iter()
            .filter(|t| **t == "reporter.reminded")
            .count(),
        1
    );
    assert_eq!(reminders(&setup).await, 0);
}

#[sqlx::test]
async fn a_failed_post_still_leaves_the_reminder_recorded(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = asked(&setup).await;
    setup.rig.bench.app.forge.fail(writer_support::failing(
        bauherr_forge::fake::Op::CommentOnIssue,
        writer_support::github("POST", 500, "down"),
        None,
    ));
    remind(&setup, TimeDelta::days(8)).await;
    assert_eq!(
        types(&setup, id)
            .await
            .iter()
            .filter(|t| **t == "reporter.reminded")
            .count(),
        1
    );
}
