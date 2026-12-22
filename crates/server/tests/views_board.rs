#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::manual_assert_eq
)]

mod common;
mod views_support;

use bauherr_core::events::Stage;
use bauherr_core::intake::INTAKE_LABEL;
use bauherr_core::lifecycle::Role;
use bauherr_core::views::status::{TicketState, TicketStatus};
use bauherr_server::views::board::{
    Board, BoardCard, BoardScope, ParentScope, RelationCounts, RelationKind, board, held_of,
    lane_cursor, lane_more, relation_counts,
};
use bauherr_server::views::lanes::{ByStage, LaneCursor};
use bauherr_server::views::rows::RowFilter;
use chrono::{DateTime, Utc};
use common::{NOW, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{DAY, HOUR, Item, Spec, ev, ev_with, mirror_item, record, seed};

fn now() -> DateTime<Utc> {
    at(NOW)
}

fn filter(workspace: i64) -> RowFilter {
    RowFilter::new(workspace, now())
}

async fn load(app: &TestApp, filter: &RowFilter, limit: Option<i64>, scope: BoardScope) -> Board {
    let mut conn = app.pool.acquire().await.unwrap();
    board(&mut conn, filter, limit, scope).await.unwrap()
}

fn ids(cards: &[BoardCard]) -> Vec<i64> {
    cards.iter().map(|card| card.record_id).collect()
}

fn lanes_of(board: &Board) -> [Vec<i64>; 6] {
    let stages = &board.stages;
    [
        ids(&stages.intake),
        ids(&stages.brief),
        ids(&stages.build),
        ids(&stages.verify),
        ids(&stages.ship),
        ids(&stages.done),
    ]
}

fn card(board: &Board, id: i64) -> &BoardCard {
    let stages = &board.stages;
    [
        &stages.intake,
        &stages.brief,
        &stages.build,
        &stages.verify,
        &stages.ship,
        &stages.done,
        &board.parked,
    ]
    .into_iter()
    .flatten()
    .find(|card| card.record_id == id)
    .unwrap()
}

#[sqlx::test]
async fn every_ticket_stands_in_the_lane_of_its_stage_in_board_order(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = load(
        &app,
        &filter(world.alpha.workspace),
        None,
        BoardScope::default(),
    )
    .await;

    assert_eq!(
        lanes_of(&found),
        [
            vec![t.intake_queued, t.intake_asking],
            vec![t.other_product, t.brief_card],
            vec![t.building, t.stuck],
            vec![t.verifying],
            vec![],
            vec![t.done, t.closed],
        ],
        "by rank then entry: the ticket closed 20 days ago and the other Workspace's ticket are not there"
    );
    assert_eq!(ids(&found.parked), [t.parked]);
    assert_eq!((found.held.len(), found.totals), (0, None));
}

#[sqlx::test]
async fn a_card_carries_its_status_state_detail_and_run_facts(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = load(
        &app,
        &filter(world.alpha.workspace),
        None,
        BoardScope::default(),
    )
    .await;

    let cases = [
        (
            t.intake_queued,
            TicketStatus::Queued,
            TicketState::Agents,
            None,
        ),
        (
            t.intake_asking,
            TicketStatus::QuestionDrafted,
            TicketState::Others,
            Some("Question round 1"),
        ),
        (
            t.brief_card,
            TicketStatus::BriefNeedsApproval,
            TicketState::Owner,
            None,
        ),
        (
            t.building,
            TicketStatus::Building,
            TicketState::Agents,
            Some("Changing it"),
        ),
        (
            t.verifying,
            TicketStatus::WaitingForSession,
            TicketState::Owner,
            Some("Round 2"),
        ),
        (t.done, TicketStatus::Accepted, TicketState::None, None),
        (t.closed, TicketStatus::Closed, TicketState::None, None),
        (t.parked, TicketStatus::Parked, TicketState::None, None),
        (t.stuck, TicketStatus::FailedRuns, TicketState::Stuck, None),
    ];
    for (id, status, state, detail) in cases {
        let card = card(&found, id);
        assert_eq!(
            (card.status, card.state, card.detail.as_deref()),
            (status, state, detail),
            "ticket {id}"
        );
    }

    let building = card(&found, t.building);
    assert_eq!(
        serde_json::to_value(building).unwrap()["adopted"],
        json!({ "pr": 50, "author": "bob" })
    );
    assert_eq!(
        (
            building.criteria.map(|c| (c.met, c.total)),
            building.progress.map(|p| (p.step, p.of)),
            building.silent_minutes,
            building
                .run
                .as_ref()
                .map(|run| (run.role, run.leased_by.as_deref())),
        ),
        (
            Some((1, 2)),
            Some((2, 3)),
            Some(25),
            Some((Role::Builder, Some("builder-1")))
        )
    );
    let verifying = card(&found, t.verifying);
    let no_session = verifying.no_session.as_ref().unwrap();
    assert_eq!(
        (no_session.role, no_session.since.as_str()),
        (Role::Reviewer, "2026-11-19T09:30:00.000Z")
    );
    assert_eq!(card(&found, t.intake_queued).no_session, None);
    assert_eq!(
        card(&found, t.closed)
            .closed_as
            .map(bauherr_core::events::Closed::as_str),
        Some("duplicate")
    );
    assert_eq!(
        card(&found, t.done).criteria.map(|c| (c.met, c.total)),
        Some((1, 1))
    );
    assert_eq!(
        card(&found, t.brief_card)
            .card_kind
            .map(bauherr_core::lifecycle::CardKind::as_str),
        Some("brief")
    );
    assert_eq!(
        card(&found, t.parked).parked_reason.as_deref(),
        Some("waiting for the vendor")
    );
    assert_eq!(
        card(&found, t.stuck).card_reason.as_deref(),
        Some("failed-runs")
    );
}

#[sqlx::test]
async fn a_card_has_the_relations_of_its_ticket_and_none_otherwise(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = load(
        &app,
        &filter(world.alpha.workspace),
        None,
        BoardScope::default(),
    )
    .await;

    let relations = |id| serde_json::to_value(&card(&found, id).relations).unwrap();
    assert_eq!(
        relations(t.building)["blocks"],
        json!([{ "number": 5, "title": "Show export progress", "stage": "Verify", "recordId": t.verifying }])
    );
    let verifying = relations(t.verifying);
    assert_eq!(verifying["blockedBy"][0]["number"], 4);
    assert_eq!(verifying["parent"]["number"], 3);
    assert_eq!(verifying["parent"]["parts"]["total"], 1);
    assert_eq!(relations(t.brief_card)["parts"]["tickets"][0]["number"], 5);
    assert_eq!(relations(t.intake_queued), json!(null));
}

#[sqlx::test]
async fn a_ticket_sent_back_shows_the_stage_it_went_back_from(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let back = record(
        &app.pool,
        &world.alpha,
        Spec::new(20, "build", "agents").events(vec![
            ev(5 * HOUR, "intake.accepted"),
            ev_with(4 * HOUR, "brief.approved", json!({ "by": "owner" })),
            ev_with(3 * HOUR, "build.submitted", json!({ "pr": 60 })),
            ev_with(2 * HOUR, "verify.changes", json!({})),
        ]),
    )
    .await;
    let found = load(
        &app,
        &filter(world.alpha.workspace),
        None,
        BoardScope::default(),
    )
    .await;

    let card = card(&found, back);
    let from = card.back_from.as_ref().unwrap();
    assert_eq!(
        (from.stage, from.at.as_str(), card.detail.as_deref()),
        (Stage::Verify, "2026-11-19T08:00:00.000Z", Some("Round 2"))
    );
    assert!(
        found
            .stages
            .build
            .iter()
            .filter(|card| card.record_id != back)
            .all(|card| card.back_from.is_none())
    );
}

#[sqlx::test]
async fn a_lane_shows_its_first_cards_and_every_parked_one(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let f = filter(world.alpha.workspace);

    let one = load(&app, &f, Some(1), BoardScope::default()).await;
    assert_eq!(
        lanes_of(&one),
        [
            vec![t.intake_queued],
            vec![t.other_product],
            vec![t.building],
            vec![t.verifying],
            vec![],
            vec![t.done]
        ]
    );
    assert_eq!(ids(&one.parked), [t.parked]);

    let none = load(&app, &f, Some(0), BoardScope::default()).await;
    assert_eq!(lanes_of(&none), <[Vec<i64>; 6]>::default());
    assert_eq!(
        ids(&none.parked),
        [t.parked],
        "parked tickets ignore the limit"
    );
    assert_eq!(none.totals, None);
}

#[sqlx::test]
async fn the_done_lane_keeps_tickets_that_ended_within_seven_days(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let six_days = record(
        &app.pool,
        &world.alpha,
        Spec::new(21, "done", "nobody").events(vec![ev_with(
            6 * DAY,
            "intake.closed",
            json!({ "reason": "not-planned" }),
        )]),
    )
    .await;
    let touched_after = record(
        &app.pool,
        &world.alpha,
        Spec::new(22, "done", "nobody").events(vec![
            ev_with(8 * DAY, "intake.closed", json!({ "reason": "not-planned" })),
            ev(HOUR, "request.commented"),
        ]),
    )
    .await;
    let archived = record(
        &app.pool,
        &world.alpha,
        Spec::new(23, "done", "nobody").events(vec![ev_with(
            DAY,
            "ticket.closed",
            json!({ "reason": "archived" }),
        )]),
    )
    .await;
    let f = filter(world.alpha.workspace);

    for limit in [None, Some(30)] {
        let found = load(&app, &f, limit, BoardScope::default()).await;
        let done = ids(&found.stages.done);
        assert!(
            [t.done, six_days].iter().all(|id| done.contains(id)),
            "{limit:?}: {done:?}"
        );
        assert!(
            [t.old_closed, touched_after, archived]
                .iter()
                .all(|id| !done.contains(id)),
            "{limit:?}: ended more than a week ago or archived: {done:?}"
        );
    }
}

#[sqlx::test]
async fn a_lane_continues_after_its_cursor_by_rank_then_entry_then_id(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let mut spare = Vec::new();
    for (number, rank, created) in [(30, 50.0, 10), (31, 50.0, 20), (32, 40.0, 5)] {
        let mut spec = Spec::new(number, "intake", "agents").created(created);
        spec.rank = rank;
        spare.push(record(&app.pool, &world.alpha, spec).await);
    }
    let f = filter(world.alpha.workspace);
    let mut conn = app.pool.acquire().await.unwrap();

    let all = board(&mut conn, &f, None, BoardScope::default())
        .await
        .unwrap();
    assert_eq!(
        ids(&all.stages.intake),
        [
            t.intake_queued,
            t.intake_asking,
            spare[2],
            spare[1],
            spare[0]
        ],
        "rank 50 ties break by entry (created 20 minutes ago before 10), then id"
    );

    let first = board(&mut conn, &f, Some(2), BoardScope::default())
        .await
        .unwrap();
    assert_eq!(
        ids(&first.stages.intake),
        [t.intake_queued, t.intake_asking]
    );
    let cursor = lane_cursor(first.stages.intake.last().unwrap());
    assert_eq!(cursor.id, t.intake_asking);

    let mut seen = Vec::new();
    let mut after = cursor;
    loop {
        let more = lane_more(
            &mut conn,
            &f,
            Stage::Intake,
            &after,
            2,
            BoardScope::default(),
        )
        .await
        .unwrap();
        let Some(last) = more.last() else { break };
        after = lane_cursor(last);
        seen.extend(ids(&more));
    }
    assert_eq!(
        seen,
        [spare[2], spare[1], spare[0]],
        "each card once, in order"
    );

    let tied = LaneCursor {
        rank: 50.0,
        entered_at: lane_cursor(&all.stages.intake[3]).entered_at,
        id: spare[1],
    };
    let rest = lane_more(
        &mut conn,
        &f,
        Stage::Intake,
        &tied,
        10,
        BoardScope::default(),
    )
    .await
    .unwrap();
    assert_eq!(ids(&rest), [spare[0]]);
}

#[sqlx::test]
async fn a_lane_continues_with_the_relation_scope_and_never_with_parked_tickets(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let f = filter(world.alpha.workspace);
    let mut conn = app.pool.acquire().await.unwrap();
    let start = LaneCursor {
        rank: -1.0,
        entered_at: "2000-01-01T00:00:00.000Z".to_owned(),
        id: 0,
    };

    let blocking = BoardScope {
        relation: Some(RelationKind::Blocking),
        parent: None,
    };
    let more = lane_more(&mut conn, &f, Stage::Build, &start, 10, blocking)
        .await
        .unwrap();
    assert_eq!(ids(&more), [t.building]);
    let more = lane_more(
        &mut conn,
        &f,
        Stage::Build,
        &start,
        10,
        BoardScope::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        ids(&more),
        [t.building, t.stuck],
        "the parked ticket of the lane is not offered"
    );
}

#[sqlx::test]
async fn relation_scopes_narrow_the_board_to_matching_tickets(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let f = filter(world.alpha.workspace);
    let everyone = [
        t.intake_queued,
        t.intake_asking,
        t.other_product,
        t.brief_card,
        t.building,
        t.stuck,
        t.verifying,
        t.done,
        t.closed,
    ];
    let without_child: Vec<i64> = everyone
        .iter()
        .copied()
        .filter(|id| *id != t.verifying)
        .collect();
    let cases = [
        (Some(RelationKind::Blocking), None, vec![t.building]),
        (Some(RelationKind::Blocked), None, vec![t.verifying]),
        (None, Some(ParentScope::With), vec![t.verifying]),
        (None, Some(ParentScope::Without), without_child),
        (
            Some(RelationKind::Blocking),
            Some(ParentScope::With),
            vec![],
        ),
        (
            Some(RelationKind::Blocked),
            Some(ParentScope::With),
            vec![t.verifying],
        ),
        (
            Some(RelationKind::Blocking),
            Some(ParentScope::Without),
            vec![t.building],
        ),
    ];
    for (relation, parent, expected) in cases {
        let found = load(&app, &f, None, BoardScope { relation, parent }).await;
        let mut shown: Vec<i64> = lanes_of(&found).into_iter().flatten().collect();
        shown.extend(ids(&found.parked));
        shown.sort_unstable();
        let mut expected = expected;
        if parent == Some(ParentScope::Without) && relation.is_none() {
            expected.push(t.parked);
        }
        expected.sort_unstable();
        assert_eq!(shown, expected, "{relation:?} {parent:?}");
        assert!(found.held.is_empty(), "held issues only without a scope");
    }
}

#[sqlx::test]
async fn lane_totals_come_with_a_scope_and_a_limit_and_count_every_card_of_the_lane(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let f = filter(world.alpha.workspace);
    let without = BoardScope {
        relation: None,
        parent: Some(ParentScope::Without),
    };

    let limited = load(&app, &f, Some(1), without).await;
    assert_eq!(
        limited.totals,
        Some(ByStage {
            intake: 2,
            brief: 2,
            build: 2,
            verify: 0,
            ship: 0,
            done: 2
        }),
        "parked tickets and the ticket with a parent are not counted"
    );
    assert_eq!(limited.stages.intake.len(), 1);
    assert_eq!(load(&app, &f, None, without).await.totals, None);
    assert_eq!(
        load(&app, &f, Some(1), BoardScope::default()).await.totals,
        None
    );

    let nothing = BoardScope {
        relation: Some(RelationKind::Blocking),
        parent: Some(ParentScope::With),
    };
    let empty = load(&app, &f, Some(5), nothing).await;
    assert_eq!(lanes_of(&empty), <[Vec<i64>; 6]>::default());
    assert_eq!(empty.totals, Some(ByStage::default()));
}

#[sqlx::test]
async fn relation_counts_cover_live_tickets_in_scope(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let f = filter(world.alpha.workspace);
    let mut conn = app.pool.acquire().await.unwrap();

    assert_eq!(
        relation_counts(&mut conn, &f).await.unwrap(),
        RelationCounts {
            blocking: 1,
            blocked: 1
        }
    );
    assert_eq!(
        relation_counts(&mut conn, &f.clone().product(world.other_product))
            .await
            .unwrap(),
        RelationCounts {
            blocking: 0,
            blocked: 0
        }
    );
    sqlx::query("UPDATE records SET waiting_on = 'nobody' WHERE id = $1")
        .bind(world.tickets.building)
        .execute(&mut *conn)
        .await
        .unwrap();
    assert_eq!(
        relation_counts(&mut conn, &f).await.unwrap(),
        RelationCounts {
            blocking: 0,
            blocked: 1
        },
        "an ended ticket no longer blocks"
    );
}

async fn issue(app: &TestApp, world: &views_support::Seeded, number: i32) -> i64 {
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        common::REPO,
        Item::issue(number, "Outside issue"),
    )
    .await
}

#[sqlx::test]
async fn issues_intake_holds_back_are_listed_with_their_reason(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    let outside = issue(&app, &world, 20).await;
    let labelled = issue(&app, &world, 21).await;
    let over_budget = issue(&app, &world, 22).await;
    let trusted = issue(&app, &world, 23).await;
    let bot = issue(&app, &world, 24).await;
    let assigned = issue(&app, &world, 25).await;
    for (id, author, trusted_author, is_bot, labels, assignees) in [
        (outside, "carl", false, false, json!([]), json!([])),
        (
            labelled,
            "carl",
            false,
            false,
            json!([INTAKE_LABEL]),
            json!([]),
        ),
        (
            over_budget,
            "dina",
            false,
            false,
            json!([INTAKE_LABEL]),
            json!([]),
        ),
        (trusted, "tess", true, false, json!([]), json!([])),
        (bot, "bot", false, true, json!([]), json!([])),
        (
            assigned,
            "carl",
            false,
            false,
            json!([]),
            json!(["someone"]),
        ),
    ] {
        sqlx::query(
            "UPDATE mirror_items SET author = $2, author_trusted = $3, author_is_bot = $4, labels = $5, \
             assignees = $6 WHERE id = $1",
        )
        .bind(id)
        .bind(author)
        .bind(trusted_author)
        .bind(is_bot)
        .bind(labels)
        .bind(assignees)
        .execute(&app.pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE products SET outside_issues_per_day = 1 WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    let mut earlier = Spec::new(26, "intake", "agents").created(2 * HOUR);
    earlier.reporter = "dina";
    let admitted = record(&app.pool, &world.alpha, earlier).await;
    sqlx::query(
        "UPDATE records SET data = jsonb_set(data, '{source,external}', 'true') WHERE id = $1",
    )
    .bind(admitted)
    .execute(&app.pool)
    .await
    .unwrap();
    let mut conn = app.pool.acquire().await.unwrap();

    let held = held_of(&mut conn, &filter(w)).await.unwrap();
    let summary: Vec<(i64, i64, &str, &str)> = held
        .iter()
        .map(|item| {
            (
                item.item_id,
                item.number,
                item.author.as_str(),
                item.reason.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (outside, 20, "carl", "outside-author"),
            (over_budget, 22, "dina", "budget")
        ]
    );
    assert_eq!(held[0].url, "https://forge.test/acme/app/20");
    assert_eq!(held[0].title, "Outside issue");
    assert_eq!(held[0].repo, "acme/app");

    let found = load(&app, &filter(w), None, BoardScope::default()).await;
    assert_eq!(found.held, held, "the board lists them");
    assert!(
        held_of(&mut conn, &filter(world.beta.workspace))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        held_of(&mut conn, &filter(w).product(world.other_product))
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn another_workspace_and_a_product_filter_narrow_the_board(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;

    let beta = load(
        &app,
        &filter(world.beta.workspace),
        None,
        BoardScope::default(),
    )
    .await;
    assert_eq!(
        lanes_of(&beta),
        [
            vec![world.beta_ticket],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![]
        ]
    );
    assert_eq!(card(&beta, world.beta_ticket).title, "Beta ticket");

    let other = load(
        &app,
        &filter(world.alpha.workspace).product(world.other_product),
        None,
        BoardScope::default(),
    )
    .await;
    assert_eq!(lanes_of(&other)[1], [world.tickets.other_product]);
    assert_eq!(lanes_of(&other).iter().map(Vec::len).sum::<usize>(), 1);
}
