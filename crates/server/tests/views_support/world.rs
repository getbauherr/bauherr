//! The seeded world: two Workspaces with Products, Tickets, runs, mirror items and sessions.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::{
    DAY, HEAD, HOUR, Item, PATCH, PNG, RunSpec, Spec, agent_session, ago, attachment, ev, ev_with,
    happy_path, mirror_item, record, relation, run,
};
use crate::common::{
    REPO, TestApp, World, account, assignment, membership, product, ticket_source,
};

/// The names of the tickets of the alpha Workspace.
#[derive(Debug, Clone, Copy)]
pub struct Tickets {
    pub intake_queued: i64,
    pub intake_asking: i64,
    pub brief_card: i64,
    pub building: i64,
    pub verifying: i64,
    pub done: i64,
    pub closed: i64,
    pub parked: i64,
    pub stuck: i64,
    pub other_product: i64,
    pub old_closed: i64,
}

/// What the seeded world holds. `alpha` is the Workspace under test, `beta` another one with a ticket of the
/// same repository and number.
#[derive(Debug, Clone, Copy)]
pub struct Seeded {
    pub alpha: World,
    pub beta: World,
    pub bauherr: i64,
    pub product_owner: i64,
    pub other_product: i64,
    pub other_source: i64,
    pub tickets: Tickets,
    pub beta_ticket: i64,
    pub brief_run: i64,
    pub mockup: i64,
    pub pull_item: i64,
    pub issue_items: [i64; 3],
}

const OTHER_REPO: &str = "acme/other";

/// Seeds both Workspaces. Layout of `alpha` (Product `p`, repository `acme/app`, numbers 1 to 9):
///
/// | # | where | notes |
/// |---|---|---|
/// | 1 | intake, agents | queued builder run, a builder session is connected |
/// | 2 | intake, reporter | `intake.asked` round 1 |
/// | 3 | brief, owner | brief card, a mockup, two criteria |
/// | 4 | build, agents | claimed builder run with plan steps, adopted PR 50, blocks 5 |
/// | 5 | verify, agents | queued reviewer run and no reviewer session; part of 3 |
/// | 6 | done | accepted, runs with gateway cost |
/// | 7 | done | closed as duplicate |
/// | 8 | build, owner | parked |
/// | 9 | build, owner | question card `failed-runs` (stuck) |
///
/// Product `q` (repository `acme/other`) has ticket 1; ticket 10 of `p` closed 20 days ago.
pub async fn seed(app: &TestApp) -> Seeded {
    let pool = &app.pool;
    let alpha = World::seed(pool, "alpha").await;
    let beta = World::seed(pool, "beta").await;
    let bauherr = account(pool, "bauherr@example.com", "bauherr").await;
    membership(pool, bauherr, alpha.workspace, "workspace").await;
    let product_owner = account(pool, "owner@example.com", "product-owner").await;
    membership(pool, product_owner, alpha.workspace, "products").await;
    assignment(pool, product_owner, alpha.workspace, alpha.product).await;
    let other_product = product(pool, alpha.workspace, "q").await;
    let other_source = ticket_source(
        pool,
        alpha.workspace,
        other_product,
        alpha.connection,
        OTHER_REPO,
    )
    .await;

    agent_session(pool, &alpha, "builder-1", "builder", 1).await;

    let intake_queued = record(
        pool,
        &alpha,
        Spec::new(1, "intake", "agents").created(30).events(vec![]),
    )
    .await;
    run(
        pool,
        &alpha,
        intake_queued,
        RunSpec::new("intake", "builder", "queued", 20),
    )
    .await;

    let intake_asking = record(
        pool,
        &alpha,
        Spec::new(2, "intake", "reporter")
            .created(3 * HOUR)
            .events(vec![ev_with(
                2 * HOUR,
                "intake.asked",
                json!({ "round": 1 }),
            )]),
    )
    .await;

    let brief_card = record(
        pool,
        &alpha,
        Spec::new(3, "brief", "owner")
            .criteria(vec![("c1", "open"), ("c2", "open")])
            .card(json!({ "card": "brief", "reason": "approve", "options": ["approve", "changes"], "seq": 2 }))
            .events(vec![
                ev(5 * HOUR, "intake.accepted"),
                ev_with(4 * HOUR, "brief.submitted", json!({ "runId": "2" })),
            ]),
    )
    .await;
    let brief_run = run(
        pool,
        &alpha,
        brief_card,
        RunSpec::new("brief", "builder", "submitted", 5 * HOUR).span(5 * HOUR - 2, 4 * HOUR),
    )
    .await;
    let mockup = attachment(
        pool,
        &alpha,
        brief_card,
        brief_run,
        "mockup",
        "List (wide)",
        &PNG,
    )
    .await;

    let building = record(
        pool,
        &alpha,
        Spec::new(4, "build", "agents")
            .criteria(vec![("c1", "met"), ("c2", "open")])
            .plan(vec!["Read the code", "Change it", "Test it"])
            .adopted(50)
            .events(vec![
                ev(6 * HOUR, "intake.accepted"),
                ev_with(5 * HOUR, "brief.submitted", json!({ "runId": "2" })),
                ev_with(4 * HOUR, "brief.approved", json!({ "by": "owner" })),
            ]),
    )
    .await;
    run(
        pool,
        &alpha,
        building,
        RunSpec::new("build", "builder", "claimed", 3 * HOUR)
            .claimed_by("builder-1", 3 * HOUR - 1, 25)
            .steps(json!([
                { "at": ago(3 * HOUR).to_rfc3339(), "text": "Reading the code", "planStep": 1 },
                { "at": ago(HOUR).to_rfc3339(), "text": "Changing it", "planStep": 2 }
            ])),
    )
    .await;

    let verifying = record(
        pool,
        &alpha,
        Spec::new(5, "verify", "agents").events(vec![
            ev(7 * HOUR, "intake.accepted"),
            ev_with(6 * HOUR, "brief.approved", json!({ "by": "owner" })),
            ev_with(
                HOUR,
                "build.submitted",
                json!({ "runId": "3", "patchId": PATCH, "headSha": HEAD, "pr": 51 }),
            ),
            ev_with(
                40,
                "verify.changes",
                json!({ "runId": "4", "patchId": PATCH }),
            ),
        ]),
    )
    .await;
    run(
        pool,
        &alpha,
        verifying,
        RunSpec::new("verify", "reviewer", "queued", 30),
    )
    .await;

    let done = record(
        pool,
        &alpha,
        Spec::new(6, "done", "nobody")
            .created(2 * HOUR + 205)
            .criteria(vec![("c1", "met")])
            .events(happy_path(2 * HOUR)),
    )
    .await;
    let start = 2 * HOUR + 200;
    for (stage, role, created, started, finished, cost) in [
        ("intake", "builder", 0, 2, 6, Some(500_000)),
        ("brief", "builder", 6, 8, 20, Some(1_000_000)),
        ("build", "builder", 50, 55, 115, Some(2_000_000)),
        ("verify", "reviewer", 115, 116, 126, None),
    ] {
        let mut spec = RunSpec::new(stage, role, "submitted", start - created)
            .span(start - started, start - finished);
        if let Some(micro) = cost {
            spec = spec.cost(micro);
        }
        run(pool, &alpha, done, spec).await;
    }

    let closed = record(
        pool,
        &alpha,
        Spec::new(7, "intake", "nobody")
            .created(3 * DAY)
            .events(vec![ev_with(
                3 * DAY - 10,
                "intake.closed",
                json!({ "reason": "duplicate" }),
            )]),
    )
    .await;

    let parked = record(
        pool,
        &alpha,
        Spec::new(8, "build", "nobody")
            .parked("waiting for the vendor")
            .events(vec![ev(8 * HOUR, "intake.accepted")]),
    )
    .await;

    let stuck = record(
        pool,
        &alpha,
        Spec::new(9, "build", "owner")
            .card(json!({
                "card": "question", "reason": "failed-runs", "options": ["retry", "park"],
                "text": "Three runs failed.", "seq": 5
            }))
            .events(vec![ev(9 * HOUR, "intake.accepted")]),
    )
    .await;

    let other_ticket = record(
        pool,
        &alpha,
        Spec::new(1, "brief", "agents")
            .product(other_product, OTHER_REPO)
            .events(vec![ev(HOUR, "intake.accepted")]),
    )
    .await;

    let old_closed = record(
        pool,
        &alpha,
        Spec::new(10, "done", "nobody")
            .created(21 * DAY)
            .events(vec![ev_with(
                20 * DAY,
                "intake.closed",
                json!({ "reason": "not-planned" }),
            )]),
    )
    .await;

    let titles = [
        (1, "Export fails on empty lists"),
        (2, "Which format is meant"),
        (3, "Add a CSV export"),
        (4, "Fix the export header"),
        (5, "Show export progress"),
        (6, "Rename the export button"),
        (7, "Export fails (duplicate)"),
        (8, "Wait for the vendor"),
        (9, "Flaky export test"),
    ];
    let mut items = Vec::new();
    for (number, title) in titles {
        items.push(
            mirror_item(
                pool,
                &alpha,
                alpha.source,
                alpha.product,
                REPO,
                Item::issue(number, title),
            )
            .await,
        );
    }
    mirror_item(
        pool,
        &alpha,
        other_source,
        other_product,
        OTHER_REPO,
        Item::issue(1, "Other product ticket"),
    )
    .await;
    let pull_item = mirror_item(
        pool,
        &alpha,
        alpha.source,
        alpha.product,
        REPO,
        Item::pull(50, "Fix the export header", vec![4]),
    )
    .await;
    relation(pool, &alpha, "blocks", items[3], items[4]).await;
    relation(pool, &alpha, "part-of", items[4], items[2]).await;

    let beta_ticket = record(
        pool,
        &beta,
        Spec::new(1, "intake", "agents").created(30).events(vec![]),
    )
    .await;
    mirror_item(
        pool,
        &beta,
        beta.source,
        beta.product,
        REPO,
        Item::issue(1, "Beta ticket"),
    )
    .await;
    mirror_item(
        pool,
        &beta,
        beta.source,
        beta.product,
        REPO,
        Item::pull(50, "Beta pull", vec![1]),
    )
    .await;

    Seeded {
        alpha,
        beta,
        bauherr,
        product_owner,
        other_product,
        other_source,
        tickets: Tickets {
            intake_queued,
            intake_asking,
            brief_card,
            building,
            verifying,
            done,
            closed,
            parked,
            stuck,
            other_product: other_ticket,
            old_closed,
        },
        beta_ticket,
        brief_run,
        mockup,
        pull_item,
        issue_items: [items[2], items[3], items[4]],
    }
}
