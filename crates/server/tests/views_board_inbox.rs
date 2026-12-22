#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use bauherr_core::views::status::TicketStatus;
use bauherr_server::views::board::BoardCard;
use bauherr_server::views::inbox::{
    Inbox, InboxChunk, InboxCursor, InboxGroup, InboxSizes, inbox_more, load_inbox,
};
use bauherr_server::views::rows::RowFilter;
use common::{NOW, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{DAY, HOUR, Spec, agent_session, ev, ev_with, record, seed};

const ALL: InboxSizes = InboxSizes {
    you: 50,
    working: 50,
    others: 50,
    done: 50,
};

fn filter(workspace: i64) -> RowFilter {
    RowFilter::new(workspace, at(NOW))
}

async fn inbox(app: &TestApp, filter: &RowFilter, sizes: InboxSizes) -> Inbox {
    let mut conn = app.pool.acquire().await.unwrap();
    load_inbox(&mut conn, filter, sizes).await.unwrap()
}

fn ids(chunk: &InboxChunk) -> Vec<i64> {
    chunk
        .cards
        .iter()
        .map(|card: &BoardCard| card.record_id)
        .collect()
}

#[sqlx::test]
async fn tickets_fall_into_the_group_of_whoever_has_to_act(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = inbox(&app, &filter(world.alpha.workspace), ALL).await;

    assert_eq!(
        ids(&found.you),
        [t.brief_card, t.stuck, t.verifying],
        "waiting on the owner or stuck, newest first; the one no session takes comes last"
    );
    assert_eq!(ids(&found.working), [t.intake_queued, t.building]);
    assert_eq!(
        ids(&found.others),
        [t.other_product, t.intake_asking, t.parked]
    );
    assert_eq!(ids(&found.done), [t.done, t.closed]);
    assert_eq!(
        [
            found.you.total,
            found.working.total,
            found.others.total,
            found.done.total
        ],
        [3, 2, 3, 2]
    );
    let statuses: Vec<TicketStatus> = found.you.cards.iter().map(|card| card.status).collect();
    assert_eq!(
        statuses,
        [
            TicketStatus::BriefNeedsApproval,
            TicketStatus::FailedRuns,
            TicketStatus::WaitingForSession
        ]
    );
    let last = found.you.cursor.as_ref().unwrap();
    assert_eq!(
        (last.id, last.blocked, last.updated_at.as_str()),
        (t.verifying, true, "2026-11-19T09:20:00.000Z")
    );
}

#[sqlx::test]
async fn a_connected_session_takes_a_ticket_out_of_your_group_and_a_silent_one_does_not(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let f = filter(world.alpha.workspace);

    agent_session(&app.pool, &world.alpha, "reviewer-old", "reviewer", 11).await;
    assert!(
        ids(&inbox(&app, &f, ALL).await.you).contains(&t.verifying),
        "seen 11 minutes ago"
    );

    agent_session(&app.pool, &world.alpha, "reviewer-new", "reviewer", 9).await;
    let found = inbox(&app, &f, ALL).await;
    assert_eq!(ids(&found.you), [t.brief_card, t.stuck]);
    assert!(ids(&found.working).contains(&t.verifying));
    assert!(found.you.cards.iter().all(|card| card.no_session.is_none()));
}

#[sqlx::test]
async fn a_runner_product_never_waits_for_a_session(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    sqlx::query("UPDATE products SET executor = 'runner' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    let found = inbox(&app, &filter(world.alpha.workspace), ALL).await;

    assert_eq!(
        ids(&found.you),
        [world.tickets.brief_card, world.tickets.stuck]
    );
    assert!(ids(&found.working).contains(&world.tickets.verifying));
}

#[sqlx::test]
async fn pages_continue_after_the_cursor_without_repeating_a_ticket(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let f = filter(world.alpha.workspace);
    let mut conn = app.pool.acquire().await.unwrap();

    let first = load_inbox(&mut conn, &f, InboxSizes { you: 2, ..ALL })
        .await
        .unwrap();
    assert_eq!(
        (ids(&first.you), first.you.total),
        (vec![t.brief_card, t.stuck], 3)
    );

    let mut seen = ids(&first.you);
    let mut after = first.you.cursor.unwrap();
    loop {
        let more = inbox_more(&mut conn, &f, InboxGroup::You, &after, 1)
            .await
            .unwrap();
        assert_eq!(more.total, 0, "later pages do not count");
        let Some(next) = more.cursor.clone() else {
            break;
        };
        seen.extend(ids(&more));
        after = next;
    }
    assert_eq!(seen, [t.brief_card, t.stuck, t.verifying]);

    let others = inbox_more(
        &mut conn,
        &f,
        InboxGroup::Others,
        &InboxCursor {
            updated_at: "2026-11-19T09:00:00.000Z".to_owned(),
            id: t.other_product,
            blocked: false,
        },
        10,
    )
    .await
    .unwrap();
    assert_eq!(
        ids(&others),
        [t.intake_asking, t.parked],
        "older than the cursor, same group only"
    );
}

#[sqlx::test]
async fn blocked_tickets_sort_after_unblocked_ones_whatever_their_age(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let fresh = record(
        &app.pool,
        &world.alpha,
        Spec::new(30, "verify", "agents").created(5),
    )
    .await;
    sqlx::query("INSERT INTO stage_runs (workspace_id, record_id, stage, role, status, fingerprint) VALUES ($1, $2, 'verify', 'verifier', 'queued', 'f')")
        .bind(world.alpha.workspace)
        .bind(fresh)
        .execute(&app.pool)
        .await
        .unwrap();
    let found = inbox(&app, &filter(world.alpha.workspace), ALL).await;

    assert_eq!(
        ids(&found.you),
        [t.brief_card, t.stuck, fresh, t.verifying],
        "the newest blocked ticket comes first among the blocked, after every unblocked one"
    );
    let cursor = found.you.cursor.unwrap();
    assert!(cursor.blocked);
}

#[sqlx::test]
async fn the_done_group_holds_what_ended_within_a_week_and_was_not_archived(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let week_old = record(
        &app.pool,
        &world.alpha,
        Spec::new(31, "done", "nobody").events(vec![ev_with(
            6 * DAY,
            "intake.closed",
            json!({ "reason": "not-planned" }),
        )]),
    )
    .await;
    let old = record(
        &app.pool,
        &world.alpha,
        Spec::new(32, "done", "nobody").events(vec![
            ev_with(8 * DAY, "intake.closed", json!({ "reason": "not-planned" })),
            ev(HOUR, "request.commented"),
        ]),
    )
    .await;
    let archived = record(
        &app.pool,
        &world.alpha,
        Spec::new(33, "done", "nobody").events(vec![ev_with(
            DAY,
            "ticket.closed",
            json!({ "reason": "archived" }),
        )]),
    )
    .await;
    let found = inbox(&app, &filter(world.alpha.workspace), ALL).await;

    assert_eq!(ids(&found.done), [t.done, t.closed, week_old]);
    assert_eq!(found.done.total, 3);
    for id in [old, archived, t.old_closed] {
        assert!(
            ![&found.you, &found.working, &found.others, &found.done]
                .iter()
                .any(|chunk| ids(chunk).contains(&id)),
            "ticket {id} is in no group"
        );
    }
}

#[sqlx::test]
async fn a_group_asked_for_no_cards_returns_none(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let found = inbox(
        &app,
        &filter(world.alpha.workspace),
        InboxSizes {
            you: 1,
            working: 0,
            others: 0,
            done: 0,
        },
    )
    .await;

    assert_eq!(ids(&found.you), [world.tickets.brief_card]);
    for chunk in [&found.working, &found.others, &found.done] {
        assert_eq!(
            (chunk.cards.len(), chunk.total, chunk.cursor.is_none()),
            (0, 0, true)
        );
    }
}

#[sqlx::test]
async fn the_inbox_stays_within_its_workspace_and_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;

    let beta = inbox(&app, &filter(world.beta.workspace), ALL).await;
    assert_eq!(ids(&beta.others), [world.beta_ticket], "agents, but no run");
    assert_eq!(
        [&beta.you, &beta.working, &beta.done].map(|chunk| chunk.total),
        [0, 0, 0]
    );

    let other = inbox(
        &app,
        &filter(world.alpha.workspace).product(world.other_product),
        ALL,
    )
    .await;
    assert_eq!(ids(&other.others), [world.tickets.other_product]);
    assert_eq!(other.you.total + other.working.total + other.done.total, 0);
}
