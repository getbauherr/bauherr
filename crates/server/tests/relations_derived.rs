#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::events::{Actor, AppEvent, Closed, Target, WriteKind};
use bauherr_core::lifecycle::{Blocker, BlockerState};
use bauherr_core::record::schema::{ProposedRelation, RelationKind};
use bauherr_core::relations::Edge;
use bauherr_core::stages::Problem;
use bauherr_forge::fake::Op;
use bauherr_forge::{CloseReason, ForgeRead, ForgeWrite};
use bauherr_server::relations::blockers::{blocked_by_record, blockers_of};
use bauherr_server::relations::keep::create_kept;
use bauherr_server::relations::parts::{parts_of, unfinished_parts, waiting_epics_of};
use bauherr_server::relations::proposal::refused_relations;
use bauherr_server::store::events::{NewEvent, append_event};
use bauherr_server::store::records::StoredRecord;
use chrono::TimeDelta;
use common::{REPO, at};
use sqlx::PgPool;
use writer_support::{Bench, failing, github};

struct Graph {
    bench: Bench,
    /// The record of issue 3; issues 1 and 2 are mirrored without one.
    record: StoredRecord,
}

async fn graph(pool: PgPool) -> Graph {
    let bench = Bench::new(pool).await;
    bench.issues(&["one", "two", "three"]).await;
    bench.sync().await;
    let record = bench.record(3).await;
    Graph { bench, record }
}

fn proposed(kind: RelationKind, ticket: i64) -> ProposedRelation {
    ProposedRelation {
        kind,
        ticket,
        reason: "because".to_owned(),
    }
}

/// Relates two issues by number, on the forge and in the store.
async fn relate(g: &Graph, from: i64, to: i64, kind: &str) {
    let edge = Edge {
        from: g.bench.item(from).await,
        to: g.bench.item(to).await,
        kind: kind.to_owned(),
    };
    g.bench
        .writer
        .add_relation(g.record.id, edge)
        .await
        .unwrap();
}

async fn standing(g: &Graph, record: i64, stage: &str) {
    sqlx::query("UPDATE records SET stage = $2, waiting_on = 'nobody' WHERE id = $1")
        .bind(record)
        .bind(stage)
        .execute(&g.bench.app.pool)
        .await
        .unwrap();
}

async fn discard(g: &Graph, record: i64) {
    let closed = NewEvent {
        event: AppEvent::TicketClosed {
            reason: Closed::Discarded,
            note: None,
        },
        actor: Actor::Owner,
        actor_id: None,
    };
    append_event(&g.bench.app.pool, record, &closed)
        .await
        .unwrap();
}

async fn close_on_forge(g: &Graph, number: i64) {
    let forge = &g.bench.app.forge;
    forge
        .close_issue(REPO, number, CloseReason::Completed)
        .await
        .unwrap();
    g.bench.sync().await;
}

#[sqlx::test]
async fn the_relations_an_approved_brief_kept_reach_the_forge_and_the_store(pool: PgPool) {
    let g = graph(pool).await;
    let kept = [
        proposed(RelationKind::BlockedBy, 1),
        proposed(RelationKind::PartOf, 2),
    ];

    create_kept(&g.bench.writer, &g.bench.app.pool, g.record.id, &kept)
        .await
        .unwrap();

    let issue = g.bench.app.forge.get_issue(REPO, 3).await.unwrap();
    assert_eq!((issue.blocked_by, issue.parent), (vec![1], Some(2)));
    let (one, two, three) = (
        g.bench.item(1).await,
        g.bench.item(2).await,
        g.bench.item(3).await,
    );
    assert_eq!(
        g.bench.edges().await,
        [
            (one, three, "blocks".to_owned()),
            (three, two, "part-of".to_owned())
        ]
    );
}

#[sqlx::test]
async fn a_kept_relation_that_is_refused_leaves_an_event_and_the_others_are_still_written(
    pool: PgPool,
) {
    let g = graph(pool).await;
    relate(&g, 3, 1, "part-of").await;
    let refusal = github("POST", 422, "no");
    g.bench
        .app
        .forge
        .fail(failing(Op::AddBlockedBy, refusal, Some(1)));
    let kept = [
        proposed(RelationKind::BlockedBy, 99),
        proposed(RelationKind::PartOf, 2),
        proposed(RelationKind::BlockedBy, 1),
        proposed(RelationKind::BlockedBy, 2),
    ];

    create_kept(&g.bench.writer, &g.bench.app.pool, g.record.id, &kept)
        .await
        .unwrap();

    let events = g.bench.events(g.record.id).await;
    let failed: Vec<(WriteKind, i64, &str)> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::ForgeWriteFailed {
                kind,
                target,
                reason,
            } => Some((*kind, target.number, reason.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        failed,
        [
            (
                WriteKind::RelationAdd,
                3,
                "#99 and #3 must both be mirrored: sync the repository first."
            ),
            (
                WriteKind::RelationAdd,
                3,
                "#3 already is part of #1: remove that first, a ticket has one parent."
            ),
            (
                WriteKind::RelationAdd,
                3,
                "GitHub POST /repos/acme/app/x -> 422: no"
            ),
        ]
    );
    let issue = g.bench.app.forge.get_issue(REPO, 3).await.unwrap();
    assert_eq!(issue.blocked_by, [2]);
    assert_eq!(g.bench.edges().await.len(), 2);
}

#[sqlx::test]
async fn a_kept_relation_leaves_an_event_while_the_connection_is_on_hold(pool: PgPool) {
    let g = graph(pool).await;
    let until = at(common::NOW) + TimeDelta::minutes(10);
    sqlx::query("UPDATE connections SET forge_limits = $2 WHERE id = $1")
        .bind(g.bench.world.connection)
        .bind(serde_json::json!({ "pausedUntil": until, "pauseReason": "rate-limit" }))
        .execute(&g.bench.app.pool)
        .await
        .unwrap();
    let calls = g.bench.app.forge.calls().len();
    let kept = [proposed(RelationKind::BlockedBy, 1)];

    create_kept(&g.bench.writer, &g.bench.app.pool, g.record.id, &kept)
        .await
        .unwrap();

    let failed = AppEvent::ForgeWriteFailed {
        kind: WriteKind::RelationAdd,
        target: Target {
            repo: REPO.to_owned(),
            number: 3,
        },
        reason: "GitHub limit reached, resumes at 10:10 UTC".to_owned(),
    };
    assert_eq!(g.bench.events(g.record.id).await, [failed]);
    assert_eq!(g.bench.app.forge.calls().len(), calls);
    assert_eq!(g.bench.edges().await, []);
}

#[sqlx::test]
async fn a_blocker_counts_by_its_record_or_without_one_while_its_issue_is_open(pool: PgPool) {
    let g = graph(pool).await;
    let mut conn = g.bench.app.pool.acquire().await.unwrap();
    relate(&g, 2, 3, "blocks").await;
    relate(&g, 1, 3, "blocks").await;
    relate(&g, 3, 2, "relates-to").await;
    let open = |number| Blocker {
        number,
        state: BlockerState::Open,
    };

    let blockers = blockers_of(&mut conn, &g.record).await.unwrap();
    assert_eq!(blockers, [open(1), open(2)]);

    let first = g.bench.record(1).await;
    close_on_forge(&g, 1).await;
    close_on_forge(&g, 2).await;
    let blockers = blockers_of(&mut conn, &g.record).await.unwrap();
    assert_eq!(blockers, [open(1)]);

    discard(&g, first.id).await;
    let blockers = blockers_of(&mut conn, &g.record).await.unwrap();
    assert_eq!(
        blockers,
        [Blocker {
            number: 1,
            state: BlockerState::Discarded
        }]
    );
    assert_eq!(blockers_of(&mut conn, &first).await.unwrap(), []);
}

#[sqlx::test]
async fn a_ticket_knows_the_records_that_wait_for_it_at_build(pool: PgPool) {
    let g = graph(pool).await;
    let pool = &g.bench.app.pool;
    let first = g.bench.record(1).await;
    relate(&g, 1, 3, "blocks").await;
    relate(&g, 1, 2, "relates-to").await;

    assert_eq!(
        blocked_by_record(pool, &first).await.unwrap(),
        Vec::<i64>::new()
    );
    standing(&g, g.record.id, "build").await;
    assert_eq!(
        blocked_by_record(pool, &first).await.unwrap(),
        [g.record.id]
    );
    assert_eq!(
        blocked_by_record(pool, &g.record).await.unwrap(),
        Vec::<i64>::new()
    );
}

#[sqlx::test]
async fn an_epic_lists_its_parts_and_which_are_unfinished(pool: PgPool) {
    let g = graph(pool).await;
    let pool = &g.bench.app.pool;
    let mut conn = pool.acquire().await.unwrap();
    relate(&g, 1, 3, "part-of").await;
    relate(&g, 2, 3, "part-of").await;
    let first = g.bench.record(1).await;

    let parts = parts_of(&mut conn, g.record.id).await.unwrap();
    let seen: Vec<_> = parts
        .iter()
        .map(|part| {
            (
                part.number,
                part.title.as_str(),
                part.open,
                part.stage.as_deref(),
                part.record_id,
                part.finished,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (1, "one", true, Some("intake"), Some(first.id), false),
            (2, "two", true, None, None, false)
        ]
    );
    assert_eq!(parts[0].item_id, g.bench.item(1).await);

    close_on_forge(&g, 1).await;
    close_on_forge(&g, 2).await;
    let unfinished = unfinished_parts(&mut conn, g.record.id).await.unwrap();
    assert_eq!(unfinished, [1]);
    discard(&g, first.id).await;
    let unfinished = unfinished_parts(&mut conn, g.record.id).await.unwrap();
    assert_eq!(unfinished, Vec::<i64>::new());

    assert_eq!(
        waiting_epics_of(pool, first.id).await.unwrap(),
        Vec::<i64>::new()
    );
    standing(&g, g.record.id, "ship").await;
    assert_eq!(
        waiting_epics_of(pool, first.id).await.unwrap(),
        [g.record.id]
    );
    assert_eq!(
        waiting_epics_of(pool, g.record.id).await.unwrap(),
        Vec::<i64>::new()
    );
}

fn problem(at: usize, message: &str) -> Problem {
    Problem {
        path: format!("relations.{at}.ticket"),
        message: message.to_owned(),
    }
}

#[sqlx::test]
async fn proposed_relations_are_checked_against_the_stored_ones_and_each_other(pool: PgPool) {
    let g = graph(pool).await;
    let mut conn = g.bench.app.pool.acquire().await.unwrap();
    relate(&g, 3, 1, "blocks").await;
    let second_parent = "#2: #3 already is part of #1: remove that first, a ticket has one parent. Fix or drop this relation.";
    let a_loop = "#1: That would close a loop of \"blocks\": #1 blocks #3 blocks #1. Fix or drop this relation.";
    let cases = [
        (vec![proposed(RelationKind::BlockedBy, 2)], Vec::new()),
        (vec![proposed(RelationKind::BlockedBy, 99)], Vec::new()),
        (
            vec![
                proposed(RelationKind::PartOf, 1),
                proposed(RelationKind::PartOf, 2),
            ],
            vec![problem(1, second_parent)],
        ),
        (
            vec![
                proposed(RelationKind::PartOf, 2),
                proposed(RelationKind::BlockedBy, 1),
            ],
            vec![problem(1, a_loop)],
        ),
    ];
    for (relations, problems) in cases {
        let refused = refused_relations(&mut conn, g.record.id, &relations).await;
        assert_eq!(refused.unwrap(), problems);
    }
    assert_eq!(g.bench.edges().await.len(), 1);

    let unmirrored = g.bench.record(50).await;
    let relations = [proposed(RelationKind::BlockedBy, 1)];
    let refused = refused_relations(&mut conn, unmirrored.id, &relations).await;
    assert_eq!(refused.unwrap(), []);
}
