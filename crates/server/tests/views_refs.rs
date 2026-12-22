#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod views_support;

use axum::http::StatusCode;
use bauherr_core::events::Stage;
use bauherr_server::views::refs::{Sigil, load_ticket_refs};
use bauherr_server::views::relations::load_relations;
use common::{TestApp, ticket_source};
use serde_json::json;
use sqlx::PgPool;
use views_support::{Item, Spec, mirror_item, record, seed};

#[sqlx::test]
async fn a_number_in_the_ticket_repository_resolves_to_its_title_and_stage(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let refs = load_ticket_refs(&app.pool, world.alpha.workspace)
        .await
        .unwrap();

    let building = refs.resolve("acme/app", 4, Sigil::Hash).unwrap();
    assert_eq!(
        (
            building.record_id,
            building.number,
            building.title.as_str(),
            building.stage
        ),
        (t.building, 4, "Fix the export header", Stage::Build)
    );
    assert_eq!(
        refs.resolve("acme/app", 6, Sigil::Hash).unwrap().stage,
        Stage::Done
    );
    assert_eq!(
        refs.resolve("acme/app", 7, Sigil::Hash).unwrap().stage,
        Stage::Done,
        "an ended ticket reads as done"
    );
    assert_eq!(
        refs.resolve("acme/other", 1, Sigil::Hash)
            .unwrap()
            .record_id,
        t.other_product
    );
    assert_eq!(
        refs.by_id[&t.old_closed.to_string()].title,
        "#10",
        "no mirror issue: the number"
    );
    assert_eq!(refs.by_id.len(), 11);
}

#[sqlx::test]
async fn an_unknown_number_another_repository_and_another_workspace_stay_unresolved(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let refs = load_ticket_refs(&app.pool, world.alpha.workspace)
        .await
        .unwrap();

    assert_eq!(refs.resolve("acme/app", 9999, Sigil::Hash), None);
    assert_eq!(refs.resolve("other/repo", 4, Sigil::Hash), None);
    assert!(!refs.by_id.contains_key(&world.beta_ticket.to_string()));
    let beta = load_ticket_refs(&app.pool, world.beta.workspace)
        .await
        .unwrap();
    assert_eq!(
        beta.by_id.keys().collect::<Vec<_>>(),
        [&world.beta_ticket.to_string()]
    );
    assert_eq!(
        beta.resolve("acme/app", 1, Sigil::Hash).unwrap().title,
        "Beta ticket"
    );
    assert_eq!(beta.resolve("acme/app", 4, Sigil::Hash), None);
}

#[sqlx::test]
async fn a_pull_request_resolves_to_the_ticket_it_closes_and_one_that_closes_nothing_does_not(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        "acme/app",
        Item::pull(7002, "Unrelated", vec![]),
    )
    .await;
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        "acme/app",
        Item::pull(7003, "Gone", vec![5]).gone(),
    )
    .await;
    let refs = load_ticket_refs(&app.pool, world.alpha.workspace)
        .await
        .unwrap();

    assert_eq!(
        refs.resolve("acme/app", 50, Sigil::Hash).unwrap().record_id,
        world.tickets.building
    );
    assert_eq!(refs.resolve("acme/app", 7002, Sigil::Hash), None);
    assert_eq!(
        refs.resolve("acme/app", 7003, Sigil::Hash),
        None,
        "a pull request gone from the forge"
    );
}

#[sqlx::test]
async fn on_gitlab_hash_names_the_issue_and_only_bang_the_ticket_a_merge_request_closes(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let lab = "acme/lab";
    let source = ticket_source(
        &app.pool,
        world.alpha.workspace,
        world.alpha.product,
        world.alpha.connection,
        lab,
    )
    .await;
    let five = record(
        &app.pool,
        &world.alpha,
        Spec::new(5, "brief", "owner")
            .product(world.alpha.product, lab)
            .gitlab(),
    )
    .await;
    let seven = record(
        &app.pool,
        &world.alpha,
        Spec::new(7, "build", "agents")
            .product(world.alpha.product, lab)
            .gitlab(),
    )
    .await;
    mirror_item(
        &app.pool,
        &world.alpha,
        source,
        world.alpha.product,
        lab,
        Item::issue(7, "Issue seven"),
    )
    .await;
    mirror_item(
        &app.pool,
        &world.alpha,
        source,
        world.alpha.product,
        lab,
        Item::pull(5, "MR five", vec![7]),
    )
    .await;
    let refs = load_ticket_refs(&app.pool, world.alpha.workspace)
        .await
        .unwrap();

    assert_eq!(refs.resolve(lab, 5, Sigil::Hash).unwrap().record_id, five);
    assert_eq!(refs.resolve(lab, 5, Sigil::Bang).unwrap().record_id, seven);
    assert_eq!(
        refs.resolve(lab, 7, Sigil::Hash).unwrap().title,
        "Issue seven"
    );
}

#[sqlx::test]
async fn relations_are_read_per_card_and_per_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let found = load_relations(&app.pool, world.alpha.workspace)
        .await
        .unwrap();

    assert_eq!(found.len(), 3, "the blocker, the blocked and the parent");
    let blocker = &found[&t.building];
    let blocks: Vec<_> = blocker
        .blocks
        .iter()
        .map(|t| (t.number, t.title.as_str(), t.stage.as_str(), t.record_id))
        .collect();
    assert_eq!(
        blocks,
        [(5, "Show export progress", "Verify", Some(t.verifying))]
    );
    let blocked = &found[&t.verifying];
    assert_eq!(blocked.blocked_by[0].number, 4);
    assert_eq!(blocked.blocked_by[0].stage, "Build");
    let parent = blocked.parent.as_ref().unwrap();
    assert_eq!(
        (parent.ticket.number, parent.parts.total, parent.parts.done),
        (3, 1, 0)
    );
    let parts = found[&t.brief_card].parts.as_ref().unwrap();
    assert_eq!(parts.tickets[0].number, 5);

    let beta = load_relations(&app.pool, world.beta.workspace)
        .await
        .unwrap();
    assert!(beta.is_empty());
}

#[sqlx::test]
async fn the_refs_endpoint_answers_a_bauherr_with_the_refs_of_the_current_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;
    let admin = app.session(world.alpha.account).await;

    let reply = app.get_as(&admin, "/api/refs").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers["cache-control"], "no-store");
    let body = reply.json();
    assert_eq!(
        body["byId"][t.building.to_string()],
        json!({ "recordId": t.building, "number": 4, "title": "Fix the export header", "stage": "build" })
    );
    assert_eq!(body["byMention"]["acme/app#50"]["recordId"], t.building);
    assert_eq!(body["byMention"]["acme/app#6"]["stage"], "done");
    assert!(body["byId"].get(world.beta_ticket.to_string()).is_none());

    let beta = app
        .get_as(&format!("{admin}; bauherr-ws=beta"), "/api/refs")
        .await
        .json();
    assert_eq!(beta["byId"].as_object().unwrap().len(), 1);
    assert_eq!(beta["byMention"]["acme/app#1"]["title"], "Beta ticket");
}

#[sqlx::test]
async fn the_refs_endpoint_follows_the_role_matrix(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let bauherr = app.session(world.bauherr).await;
    let owner = app.session(world.product_owner).await;

    assert_eq!(
        app.get_as(&bauherr, "/api/refs").await.status,
        StatusCode::OK
    );
    let refused = app.get_as(&owner, "/api/refs").await;
    assert_eq!(
        (refused.status, refused.body.len()),
        (StatusCode::NOT_FOUND, 0),
        "a Product owner gets an empty 404"
    );
    let anonymous = app.get("/api/refs").await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.json(), json!({ "error": "Sign in first." }));

    let admin = app.session(world.alpha.account).await;
    let foreign = app
        .get_as(&format!("{bauherr}; bauherr-ws=beta"), "/api/refs")
        .await
        .json();
    assert!(
        foreign["byId"].get(world.beta_ticket.to_string()).is_none(),
        "a member of alpha cannot select beta"
    );
    assert!(
        foreign["byId"]
            .get(world.tickets.building.to_string())
            .is_some()
    );
    assert_eq!(
        app.get_as(&admin, "/api/refs/extra").await.status,
        StatusCode::NOT_FOUND
    );
}
