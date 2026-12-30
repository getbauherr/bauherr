#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use bauherr_core::events::{Closed, Stage};
use bauherr_core::lifecycle::Role;
use bauherr_core::views::stages::Ended;
use bauherr_core::views::status::WaitingOn;
use bauherr_server::views::rows::{History, RowFilter, TicketRow, TicketRowView, load_rows};
use bauherr_server::views::totals::load_totals;
use chrono::{DateTime, Utc};
use common::{NOW, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{DAY, HOUR, Spec, agent_session, ago, ev_with, happy_path, record, seed};

fn now() -> DateTime<Utc> {
    at(NOW)
}

async fn rows(pool: &PgPool, filter: &RowFilter) -> Vec<TicketRow> {
    load_rows(pool, filter).await.unwrap()
}

fn find(rows: &[TicketRow], id: i64) -> &TicketRow {
    rows.iter().find(|row| row.record_id == id).unwrap()
}

#[sqlx::test]
async fn rows_hold_every_live_ticket_and_the_recently_ended_ones_in_board_order(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;

    let order: Vec<i64> = found.iter().map(|row| row.record_id).collect();
    assert_eq!(
        order,
        [
            t.other_product,
            t.intake_queued,
            t.intake_asking,
            t.brief_card,
            t.building,
            t.verifying,
            t.done,
            t.closed,
            t.parked,
            t.stuck
        ],
        "rank, then entry into the stage, then id; the ticket closed 20 days ago is not listed"
    );

    let queued = find(&found, t.intake_queued);
    assert_eq!(queued.title, "Export fails on empty lists");
    assert_eq!(
        (queued.stage, queued.waiting_on, queued.number),
        (Stage::Intake, WaitingOn::Agents, 1)
    );
    assert_eq!(
        (
            queued.repo.as_str(),
            queued.product_name.as_str(),
            queued.kind.as_str()
        ),
        ("acme/app", "p", "bug")
    );
    assert_eq!(
        queued.entered_at,
        ago(30),
        "a ticket without events entered where it was created"
    );
    let live = queued.run.as_ref().unwrap();
    assert_eq!(
        (live.role, live.leased_by.as_deref(), live.silent_ms),
        (Role::Builder, None, None)
    );
    assert_eq!(queued.no_session, None, "a builder session is connected");
    assert!(queued.is_live());
}

#[sqlx::test]
async fn a_row_carries_the_facts_of_its_events_card_and_run(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;

    let asking = find(&found, t.intake_asking);
    assert_eq!(asking.reporter_round, Some(1));
    assert_eq!(asking.waiting_on, WaitingOn::Reporter);
    assert!(
        asking.question_drafted,
        "no question write finished after the ask"
    );

    let brief = find(&found, t.brief_card);
    let card = brief.card.as_ref().unwrap();
    assert_eq!((card.shown.reason.as_str(), card.seq), ("approve", 2));
    assert_eq!((brief.criteria.met, brief.criteria.total), (0, 2));
    assert_eq!(
        brief.entered_at,
        ago(5 * HOUR),
        "the event that entered Brief"
    );
    let moves: Vec<_> = brief.moves.iter().map(|m| m.kind.as_str()).collect();
    assert_eq!(moves, ["intake.accepted", "brief.submitted"]);

    let building = find(&found, t.building);
    assert_eq!((building.criteria.met, building.criteria.total), (1, 2));
    assert_eq!(building.plan_steps, 3);
    let adopted = building.adopted.as_ref().unwrap();
    assert_eq!((adopted.pr, adopted.author.as_str()), (50, "bob"));
    let live = building.run.as_ref().unwrap();
    assert_eq!(live.leased_by.as_deref(), Some("builder-1"));
    assert_eq!(live.step.as_deref(), Some("Changing it"));
    assert_eq!(live.plan_step, Some(2));
    assert_eq!(
        live.silent_ms,
        Some(25 * 60_000),
        "a claimed run counts silence from its last sign of life"
    );

    let verifying = find(&found, t.verifying);
    assert_eq!(verifying.verify_rounds, 1);
    assert_eq!(verifying.entered_at, ago(HOUR));
    assert_eq!(
        verifying.no_session,
        Some((Role::Reviewer, ago(30))),
        "a queued reviewer run and no reviewer session seen in ten minutes"
    );

    let stuck = find(&found, t.stuck);
    assert_eq!(stuck.card.as_ref().unwrap().shown.reason, "failed-runs");
    let parked = find(&found, t.parked);
    assert_eq!(parked.parked.as_deref(), Some("waiting for the vendor"));
    assert!(parked.is_live(), "parked counts as live");
    assert_eq!(parked.stage, Stage::Build);
}

#[sqlx::test]
async fn ended_tickets_read_as_done_with_how_they_ended(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;

    let done = find(&found, t.done);
    assert_eq!(
        (done.stage, done.ended, done.closed_as),
        (Stage::Done, Some(Ended::Accepted), None)
    );
    assert_eq!(done.ended_at, Some(ago(2 * HOUR)));
    assert_eq!(done.entered_at, ago(2 * HOUR));
    assert!(!done.is_live());

    let closed = find(&found, t.closed);
    assert_eq!(
        (closed.stage, closed.ended, closed.closed_as),
        (Stage::Done, Some(Ended::Closed), Some(Closed::Duplicate))
    );

    let all = rows(
        &app.pool,
        &RowFilter {
            history: History::All,
            ..RowFilter::new(world.alpha.workspace, now())
        },
    )
    .await;
    let old = find(&all, t.old_closed);
    assert_eq!(old.closed_as, Some(Closed::NotPlanned));
    assert_eq!(all.len(), found.len() + 1);
}

#[sqlx::test]
async fn a_ticket_ended_without_a_terminal_event_reads_as_closed_without_a_reason(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = record(
        &app.pool,
        &world.alpha,
        Spec::new(30, "build", "nobody").events(vec![ev_with(HOUR, "intake.accepted", json!({}))]),
    )
    .await;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;
    let row = find(&found, id);
    assert_eq!(
        (row.ended, row.closed_as, row.ended_at),
        (Some(Ended::Closed), None, None)
    );
}

#[sqlx::test]
async fn the_filter_narrows_by_product_ids_and_exclusions(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let base = RowFilter::new(world.alpha.workspace, now());

    let only_q = rows(&app.pool, &base.clone().product(world.other_product)).await;
    assert_eq!(
        only_q.iter().map(|r| r.record_id).collect::<Vec<_>>(),
        [t.other_product]
    );
    assert_eq!(only_q[0].title, "Other product ticket");

    assert!(
        rows(&app.pool, &base.clone().with_ids(vec![]))
            .await
            .is_empty(),
        "an empty id list selects nothing"
    );
    let two = rows(
        &app.pool,
        &base
            .clone()
            .with_ids(vec![t.done, t.stuck, world.beta_ticket]),
    )
    .await;
    assert_eq!(
        two.iter().map(|r| r.record_id).collect::<Vec<_>>(),
        [t.done, t.stuck]
    );

    let without = rows(
        &app.pool,
        &RowFilter {
            without: vec![t.done, t.stuck],
            ..base.clone()
        },
    )
    .await;
    assert_eq!(without.len(), 8);
    assert!(
        without
            .iter()
            .all(|r| r.record_id != t.done && r.record_id != t.stuck)
    );
}

#[sqlx::test]
async fn rows_never_cross_into_another_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let beta = rows(&app.pool, &RowFilter::new(world.beta.workspace, now())).await;
    assert_eq!(beta.len(), 1);
    assert_eq!(beta[0].record_id, world.beta_ticket);
    assert_eq!(
        beta[0].title, "Beta ticket",
        "same repository and number, its own mirror item"
    );
    assert!(beta[0].run.is_none());
    let asked_for_alpha_ids = rows(
        &app.pool,
        &RowFilter::new(world.beta.workspace, now()).with_ids(vec![world.tickets.done]),
    )
    .await;
    assert_eq!(asked_for_alpha_ids.len(), 0);
    let alpha = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;
    assert!(alpha.iter().all(|r| r.record_id != world.beta_ticket));
}

#[sqlx::test]
async fn totals_count_what_shipped_and_finished(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let alpha = RowFilter::new(world.alpha.workspace, now());

    let totals = load_totals(&app.pool, &alpha).await.unwrap();
    assert_eq!(totals.shipped_last7_days, 1);
    assert_eq!(
        totals.finished_last7_days, 2,
        "accepted and duplicate; the one closed 20 days ago is out"
    );
    assert_eq!(totals.median_seconds_to_accept, Some(205.0 * 60.0));
    assert_eq!(totals.first_pass_accept_rate, Some(1.0));
    assert_eq!(
        totals.exception_rate,
        Some(0.0),
        "three ended in 30 days, none asked"
    );
    assert_eq!(totals.sent_back_from_verify_last7_days, 1);
    assert_eq!(totals.sent_back_from_ship_last7_days, 0);

    let none = load_totals(&app.pool, &alpha.clone().product(world.other_product))
        .await
        .unwrap();
    assert_eq!((none.shipped_last7_days, none.finished_last7_days), (0, 0));
    assert_eq!(
        (
            none.median_seconds_to_accept,
            none.first_pass_accept_rate,
            none.exception_rate
        ),
        (None, None, None)
    );

    let beta = load_totals(&app.pool, &RowFilter::new(world.beta.workspace, now()))
        .await
        .unwrap();
    assert_eq!(
        (
            beta.shipped_last7_days,
            beta.sent_back_from_verify_last7_days
        ),
        (0, 0)
    );
}

#[sqlx::test]
async fn totals_read_the_exception_and_send_back_rates(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut events = happy_path(3 * HOUR);
    events.insert(
        2,
        ev_with(
            3 * HOUR + 150,
            "question.asked",
            json!({ "reason": "scope", "options": ["a", "b"] }),
        ),
    );
    events.push(ev_with(
        2 * HOUR + 59,
        "result.sent-back",
        json!({ "note": "again" }),
    ));
    events.push(ev_with(2 * HOUR, "result.accepted", json!({})));
    record(
        &app.pool,
        &world.alpha,
        Spec::new(40, "done", "nobody").created(DAY).events(events),
    )
    .await;

    let totals = load_totals(&app.pool, &RowFilter::new(world.alpha.workspace, now()))
        .await
        .unwrap();
    assert_eq!(totals.shipped_last7_days, 2);
    assert_eq!(
        totals.first_pass_accept_rate,
        Some(0.5),
        "one of two accepted tickets was never sent back"
    );
    assert_eq!(
        totals.exception_rate,
        Some(0.25),
        "one of four ended tickets asked a question"
    );
    assert_eq!(totals.sent_back_from_ship_last7_days, 1);
}

#[sqlx::test]
async fn an_archived_ticket_is_listed_only_with_all_of_history(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let id = record(
        &app.pool,
        &world.alpha,
        Spec::new(31, "done", "nobody").events(vec![ev_with(
            HOUR,
            "intake.closed",
            json!({ "reason": "archived" }),
        )]),
    )
    .await;
    let week = RowFilter::new(world.alpha.workspace, now());
    assert!(
        rows(&app.pool, &week)
            .await
            .iter()
            .all(|row| row.record_id != id)
    );
    let all = RowFilter {
        history: History::All,
        ..week
    };
    let found = rows(&app.pool, &all).await;
    assert_eq!(find(&found, id).closed_as, Some(Closed::Archived));
}

#[sqlx::test]
async fn a_finished_question_write_after_the_ask_clears_question_drafted(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    common::event(
        &app.pool,
        world.alpha.workspace,
        t.intake_asking,
        ago(HOUR),
        "forge.write.done",
        "factory",
        &json!({ "kind": "question" }),
    )
    .await;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;
    assert!(!find(&found, t.intake_asking).question_drafted);
    assert!(
        find(&found, t.intake_queued).question_drafted,
        "a ticket that never asked keeps the default"
    );
}

#[sqlx::test]
async fn no_session_needs_a_session_of_the_role_seen_within_ten_minutes_and_connected(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let filter = RowFilter::new(world.alpha.workspace, now());
    let waiting = |found: &[TicketRow]| find(found, t.verifying).no_session.map(|(role, _)| role);

    agent_session(&app.pool, &world.alpha, "reviewer-stale", "reviewer", 11).await;
    let gone = agent_session(&app.pool, &world.alpha, "reviewer-gone", "reviewer", 1).await;
    sqlx::query("UPDATE agent_sessions SET disconnected_at = $2 WHERE id = $1")
        .bind(gone)
        .bind(ago(0))
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        waiting(&rows(&app.pool, &filter).await),
        Some(Role::Reviewer),
        "a session seen 11 minutes ago and a disconnected one do not count"
    );

    agent_session(&app.pool, &world.alpha, "reviewer-live", "reviewer", 9).await;
    assert_eq!(waiting(&rows(&app.pool, &filter).await), None);
}

#[sqlx::test]
async fn a_runner_product_never_waits_for_a_session(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;
    let verifying = find(&found, t.verifying);
    assert_eq!(
        verifying.run.as_ref().map(|run| run.role),
        Some(Role::Reviewer)
    );
    assert_eq!(verifying.no_session, None);
}

#[sqlx::test]
async fn a_row_view_writes_the_shape_the_ui_reads(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = rows(&app.pool, &RowFilter::new(world.alpha.workspace, now())).await;
    let view = serde_json::to_value(TicketRowView::from(find(&found, t.verifying))).unwrap();
    assert_eq!(
        view["product"],
        json!({ "id": world.alpha.product, "name": "p" })
    );
    assert_eq!(view["type"], "bug");
    assert!(view.get("kind").is_none() && view.get("productId").is_none());
    assert_eq!(view["enteredAt"], "2026-11-19T09:00:00.000Z");
    assert_eq!(view["noSession"]["role"], "reviewer");
    let first = &view["moves"][0];
    assert!(first["type"].is_string() && first["at"].as_str().is_some_and(|at| at.ends_with('Z')));
    assert_eq!(view["criteria"], json!({ "met": 0, "total": 0 }));
    assert!(view["card"].is_null());
}
