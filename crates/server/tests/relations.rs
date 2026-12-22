#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::relations::Edge;
use bauherr_forge::fake::Op;
use bauherr_forge::{ForgeRead, ForgeWrite, Issue};
use bauherr_server::forge_io::writer::{MirrorStore, Place, WriteError};
use bauherr_server::relations::RelationError;
use bauherr_server::relations::relate::check_new_relation;
use bauherr_server::relations::store::insert_edge;
use bauherr_server::store::records::StoredRecord;
use common::{REPO, World, at, repository, ticket_source};
use sqlx::PgPool;
use writer_support::Bench;

struct Graph {
    bench: Bench,
    /// The mirrored items of issues 1, 2 and 3.
    items: [i64; 3],
    record: StoredRecord,
}

async fn graph(pool: PgPool) -> Graph {
    let bench = Bench::new(pool).await;
    bench.issues(&["one", "two", "three"]).await;
    bench.sync().await;
    let items = [
        bench.item(1).await,
        bench.item(2).await,
        bench.item(3).await,
    ];
    let record = bench.record(1).await;
    Graph {
        bench,
        items,
        record,
    }
}

fn edge(from: i64, to: i64, kind: &str) -> Edge {
    Edge {
        from,
        to,
        kind: kind.to_owned(),
    }
}

fn calls_of(g: &Graph, op: Op) -> usize {
    let calls = g.bench.app.forge.calls();
    calls.iter().filter(|call| call.op == op).count()
}

async fn issue(g: &Graph, number: i64) -> Issue {
    g.bench.app.forge.get_issue(REPO, number).await.unwrap()
}

/// An issue numbered 1 mirrored at another place: a second repository, or another Workspace.
async fn item_at(g: &Graph, place: Place) -> i64 {
    let stray = Issue {
        number: 1,
        ..issue(g, 1).await
    };
    let now = at(common::NOW);
    g.bench
        .mirror
        .upsert_issue(&place, &stray, now)
        .await
        .unwrap();
    sqlx::query_scalar("SELECT id FROM mirror_items WHERE source_id = $1")
        .bind(place.source)
        .fetch_one(&g.bench.app.pool)
        .await
        .unwrap()
}

async fn in_another_repository(g: &Graph) -> i64 {
    let (pool, world) = (&g.bench.app.pool, &g.bench.world);
    repository(pool, world.workspace, world.product, "acme/other").await;
    let source = ticket_source(
        pool,
        world.workspace,
        world.product,
        world.connection,
        "acme/other",
    )
    .await;
    let place = Place {
        source,
        repo: "acme/other".to_owned(),
        ..g.bench.place()
    };
    item_at(g, place).await
}

async fn in_another_workspace(g: &Graph) -> i64 {
    let beta = World::seed(&g.bench.app.pool, "beta").await;
    let place = Place {
        workspace: beta.workspace,
        product: beta.product,
        source: beta.source,
        repo: REPO.to_owned(),
    };
    item_at(g, place).await
}

#[sqlx::test]
async fn the_rules_refuse_an_edge_with_a_sentence_and_store_nothing(pool: PgPool) {
    let g = graph(pool).await;
    let [a, b, c] = g.items;
    let workspace = g.bench.world.workspace;
    let mut conn = g.bench.app.pool.acquire().await.unwrap();
    for known in [
        edge(a, b, "blocks"),
        edge(b, c, "blocks"),
        edge(c, a, "part-of"),
    ] {
        insert_edge(&mut *conn, workspace, &known).await.unwrap();
    }
    let foreign = in_another_workspace(&g).await;

    let cases = [
        (
            edge(c, a, "blocks"),
            "That would close a loop of \"blocks\": #3 blocks #1 blocks #2 blocks #3.".to_owned(),
        ),
        (
            edge(c, b, "part-of"),
            "#3 already is part of #1: remove that first, a ticket has one parent.".to_owned(),
        ),
        (
            edge(a, b, "follows"),
            "Unknown relation type \"follows\": use one of blocks, part-of, relates-to.".to_owned(),
        ),
        (edge(a, a, "blocks"), "#1 cannot blocks itself.".to_owned()),
        (
            edge(a, foreign, "relates-to"),
            format!("Ticket {foreign} is not in this Workspace."),
        ),
    ];
    for (refused, sentence) in cases {
        let error = check_new_relation(&mut conn, workspace, refused)
            .await
            .unwrap_err();
        let RelationError::Refused(refusal) = error else {
            panic!("not a refusal: {error:?}");
        };
        assert_eq!(refusal.to_string(), sentence);
    }
    assert_eq!(g.bench.edges().await.len(), 3);
}

#[sqlx::test]
async fn an_undirected_edge_is_stored_once_whichever_way_it_is_given(pool: PgPool) {
    let g = graph(pool).await;
    let [a, _, c] = g.items;
    let workspace = g.bench.world.workspace;
    let (writer, record) = (&g.bench.writer, g.record.id);
    let mut conn = g.bench.app.pool.acquire().await.unwrap();
    let add = |from, to| writer.add_relation(record, edge(from, to, "relates-to"));

    add(c, a).await.unwrap();
    let again = check_new_relation(&mut conn, workspace, edge(a, c, "relates-to")).await;
    let again = again.unwrap();
    assert_eq!(
        (again.edge, again.present),
        (edge(a, c, "relates-to"), true)
    );
    add(a, c).await.unwrap();
    assert_eq!(g.bench.edges().await, [(a, c, "relates-to".to_owned())]);

    let removed = writer.remove_relation(record, edge(c, a, "relates-to"));
    removed.await.unwrap();
    assert_eq!(g.bench.edges().await, []);
}

#[sqlx::test]
async fn a_link_set_or_removed_on_the_forge_is_stored_after_the_next_sync(pool: PgPool) {
    let g = graph(pool).await;
    let [a, b, c] = g.items;
    let forge = &g.bench.app.forge;

    forge.add_blocked_by(REPO, 2, 1).await.unwrap();
    forge.add_sub_issue(REPO, 1, 3).await.unwrap();
    g.bench.sync().await;
    let mut edges = g.bench.edges().await;
    edges.sort();
    let mut expected = [(a, b, "blocks".to_owned()), (c, a, "part-of".to_owned())];
    expected.sort();
    assert_eq!(edges, expected);

    forge.remove_blocked_by(REPO, 2, 1).await.unwrap();
    forge.remove_sub_issue(REPO, 1, 3).await.unwrap();
    g.bench.sync().await;
    assert_eq!(g.bench.edges().await, []);
}

#[sqlx::test]
async fn a_link_set_or_removed_in_the_factory_reaches_the_forge_once(pool: PgPool) {
    let g = graph(pool).await;
    let [a, b, c] = g.items;
    let (writer, record) = (&g.bench.writer, g.record.id);

    writer
        .add_relation(record, edge(a, b, "blocks"))
        .await
        .unwrap();
    writer
        .add_relation(record, edge(a, b, "blocks"))
        .await
        .unwrap();
    writer
        .add_relation(record, edge(c, a, "part-of"))
        .await
        .unwrap();

    assert_eq!(issue(&g, 2).await.blocked_by, [1]);
    assert_eq!(issue(&g, 3).await.parent, Some(1));
    assert_eq!(calls_of(&g, Op::AddBlockedBy), 1);
    assert_eq!(
        g.bench.edges().await,
        [(a, b, "blocks".to_owned()), (c, a, "part-of".to_owned())]
    );
    assert_eq!(
        g.bench.write_events(record).await,
        ["forge.write.started", "forge.write.done"].repeat(3)
    );
    g.bench.sync().await;
    assert_eq!(g.bench.edges().await.len(), 2);

    writer
        .remove_relation(record, edge(a, b, "blocks"))
        .await
        .unwrap();
    writer
        .remove_relation(record, edge(c, a, "part-of"))
        .await
        .unwrap();

    assert_eq!(issue(&g, 2).await.blocked_by, Vec::<i64>::new());
    assert_eq!(issue(&g, 3).await.parent, None);
    assert_eq!(g.bench.edges().await, []);
}

#[sqlx::test]
async fn a_relation_kept_only_in_the_factory_survives_a_sync_and_needs_no_forge_call(pool: PgPool) {
    let g = graph(pool).await;
    let [a, _, c] = g.items;
    let calls = g.bench.app.forge.calls().len();

    g.bench
        .writer
        .add_relation(g.record.id, edge(c, a, "relates-to"))
        .await
        .unwrap();

    assert_eq!(g.bench.app.forge.calls().len(), calls);
    assert_eq!(g.bench.write_events(g.record.id).await, Vec::<&str>::new());
    g.bench.sync().await;
    assert_eq!(g.bench.edges().await, [(a, c, "relates-to".to_owned())]);
}

#[sqlx::test]
async fn the_writer_refuses_a_relation_before_it_calls_the_forge(pool: PgPool) {
    let g = graph(pool).await;
    let [a, b, _] = g.items;
    let (writer, record) = (&g.bench.writer, g.record.id);
    let other = in_another_repository(&g).await;
    writer
        .add_relation(record, edge(a, b, "blocks"))
        .await
        .unwrap();
    let calls = g.bench.app.forge.calls().len();

    let cases = [
        (
            edge(b, a, "blocks"),
            "That would close a loop of \"blocks\": #2 blocks #1 blocks #2.".to_owned(),
        ),
        (
            edge(a, other, "blocks"),
            "\"blocks\" is kept on the forge, which links tickets of one repository only."
                .to_owned(),
        ),
        (
            edge(a, 0, "part-of"),
            format!("Tickets {a} and 0 must both be mirrored."),
        ),
    ];
    for (refused, sentence) in cases {
        let error = writer.add_relation(record, refused).await.unwrap_err();
        assert_eq!(error.to_string(), sentence);
    }
    g.bench.set_product_state("observing").await;
    let observing = writer.remove_relation(record, edge(a, b, "blocks")).await;
    assert!(matches!(observing, Err(WriteError::ProductObserving(_))));

    assert_eq!(g.bench.app.forge.calls().len(), calls);
    assert_eq!(g.bench.edges().await.len(), 1);
    assert_eq!(g.bench.write_events(record).await.len(), 2);
}
