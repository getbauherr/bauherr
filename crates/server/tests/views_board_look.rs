#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::manual_assert_eq
)]

mod common;
mod views_support;

use bauherr_forge::ForgeKind;
use bauherr_server::views::first_look::first_look;
use bauherr_server::views::memory_products::{MemoryProduct, memory_products};
use bauherr_server::views::someday::{SOMEDAY, someday_counts};
use common::{NOW, REPO, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use views_support::{Item, agent_session, mirror_item, seed};

async fn look(
    app: &TestApp,
    workspace: i64,
    product: i64,
) -> bauherr_server::views::first_look::FirstLook {
    let mut conn = app.pool.acquire().await.unwrap();
    first_look(&mut conn, workspace, product, at(NOW))
        .await
        .unwrap()
}

#[sqlx::test]
async fn the_first_look_counts_what_the_repository_holds_and_what_the_factory_would_do(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let found = look(&app, world.alpha.workspace, world.alpha.product).await;

    assert_eq!(found.issues.open, 9);
    assert_eq!(found.issues.ready_for_brief, 2);
    assert_eq!(found.issues.needing_information, 1);
    assert_eq!(found.issues.closed_as_duplicate, 1);
    assert_eq!(found.issues.assigned_to_person, 0);
    assert_eq!(found.issues.without_activity_for_a_year, 0);
    assert_eq!(
        (
            found.pull_requests.open,
            found.pull_requests.closing_an_issue,
            found.pull_requests.not_closing_an_issue
        ),
        (1, 1, 0)
    );
    assert!(!found.repository.sync_completed);
    assert_eq!(found.repository.issues_mirrored, 9);
    assert_eq!(found.repository.pull_requests_mirrored, 1);
    assert!(found.repository.required_checks.is_empty());
    assert_eq!(found.repository.repositories.len(), 1);
    assert_eq!(found.repository.repositories[0].repo, REPO);
}

#[sqlx::test]
async fn the_first_look_stays_within_the_workspace_and_the_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;

    let beta = look(&app, world.beta.workspace, world.beta.product).await;
    assert_eq!(beta.issues.open, 1);
    assert_eq!(beta.pull_requests.open, 1);

    let other = look(&app, world.alpha.workspace, world.other_product).await;
    assert_eq!(other.issues.open, 1);
    assert_eq!(other.repository.repositories[0].repo, "acme/other");

    let crossed = look(&app, world.beta.workspace, world.alpha.product).await;
    assert_eq!(crossed.issues.open, 0);
    assert!(crossed.repository.repositories.is_empty());
}

#[sqlx::test]
async fn stale_and_assigned_issues_and_the_required_checks_are_read_from_the_mirror(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    sqlx::query("UPDATE mirror_items SET forge_updated_at = $2 WHERE number IN (1, 2) AND kind = 'issue' AND workspace_id = $1")
        .bind(world.alpha.workspace)
        .bind(at(NOW) - chrono::TimeDelta::days(400))
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mirror_items SET assignees = $2 WHERE number = 3 AND kind = 'issue' AND workspace_id = $1")
        .bind(world.alpha.workspace)
        .bind(json!(["carol"]))
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE products SET required_checks = 'ci, lint,' WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE ticket_sources SET imported_at = $2, required_check_names = $3 WHERE id = $1",
    )
    .bind(world.alpha.source)
    .bind(at(NOW))
    .bind(json!(["ci"]))
    .execute(&app.pool)
    .await
    .unwrap();

    let found = look(&app, world.alpha.workspace, world.alpha.product).await;
    assert_eq!(found.issues.without_activity_for_a_year, 2);
    assert_eq!(found.issues.assigned_to_person, 1);
    assert_eq!(found.repository.required_checks, ["ci", "lint"]);
    assert!(found.repository.sync_completed);
    assert!(
        !found.repository.suggest_forge_checks,
        "the Product already names its checks"
    );
    sqlx::query("UPDATE products SET required_checks = NULL WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    let bare = look(&app, world.alpha.workspace, world.alpha.product).await;
    assert!(bare.repository.required_checks.is_empty());
    assert!(bare.repository.suggest_forge_checks);
    assert_eq!(
        found.repository.repositories[0].required_checks_on_forge,
        ["ci"]
    );
}

#[sqlx::test]
async fn only_pull_requests_the_factory_adopts_count_as_closing(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        REPO,
        Item::issue(30, "Untracked"),
    )
    .await;
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        REPO,
        Item::pull(31, "Fixes it", vec![30]),
    )
    .await;
    mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        REPO,
        Item::pull(32, "Unrelated", vec![]),
    )
    .await;

    let found = look(&app, world.alpha.workspace, world.alpha.product).await;
    assert_eq!(found.pull_requests.open, 3);
    assert_eq!(
        (
            found.pull_requests.closing_an_issue,
            found.pull_requests.not_closing_an_issue
        ),
        (1, 2),
        "only the adopted pull request closes a ticketed issue; an untrusted one is not taken over"
    );
}

async fn labelled(
    app: &TestApp,
    world: &views_support::Seeded,
    number: i32,
    state: &'static str,
) -> i64 {
    let id = mirror_item(
        &app.pool,
        &world.alpha,
        world.alpha.source,
        world.alpha.product,
        REPO,
        Item::issue(number, "Someday").state(state),
    )
    .await;
    sqlx::query("UPDATE mirror_items SET labels = $2 WHERE id = $1")
        .bind(id)
        .bind(json!([SOMEDAY]))
        .execute(&app.pool)
        .await
        .unwrap();
    id
}

#[sqlx::test]
async fn someday_counts_open_labelled_issues_without_a_ticket_where_the_product_excludes_the_label(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let w = world.alpha.workspace;
    labelled(&app, &world, 40, "open").await;
    labelled(&app, &world, 41, "open").await;
    labelled(&app, &world, 42, "closed").await;
    sqlx::query("UPDATE mirror_items SET labels = $2 WHERE number = 9 AND workspace_id = $1")
        .bind(w)
        .bind(json!([SOMEDAY]))
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE products SET intake_excluded_labels = $2 WHERE id = $1")
        .bind(world.alpha.product)
        .bind(json!([SOMEDAY]))
        .execute(&app.pool)
        .await
        .unwrap();
    let before = someday_counts(&app.pool, w, None).await.unwrap();
    assert_eq!(before.len(), 1);
    assert_eq!(
        (
            before[0].product,
            before[0].forge,
            before[0].repo.as_str(),
            before[0].count
        ),
        (world.alpha.product, ForgeKind::Github, REPO, 2),
        "closed issues and issues that already have a ticket are left out"
    );

    assert_eq!(
        someday_counts(&app.pool, w, Some(world.other_product))
            .await
            .unwrap(),
        []
    );
    assert_eq!(
        someday_counts(&app.pool, w, Some(world.alpha.product))
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        someday_counts(&app.pool, world.beta.workspace, None)
            .await
            .unwrap(),
        []
    );

    sqlx::query("UPDATE products SET intake_excluded_labels = '[]'::jsonb WHERE id = $1")
        .bind(world.alpha.product)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(someday_counts(&app.pool, w, None).await.unwrap(), []);
}

#[sqlx::test]
async fn memory_products_lists_the_products_of_the_workspace_by_name_with_their_first_repository(
    pool: PgPool,
) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    agent_session(&app.pool, &world.alpha, "unused", "builder", 1).await;
    sqlx::query("UPDATE products SET risk_areas = $2 WHERE id = $1")
        .bind(world.alpha.product)
        .bind(json!(["payments"]))
        .execute(&app.pool)
        .await
        .unwrap();

    let found = memory_products(&app.pool, world.alpha.workspace)
        .await
        .unwrap();
    assert_eq!(
        found,
        [
            MemoryProduct {
                id: world.alpha.product,
                name: "p".to_owned(),
                risk_areas: vec!["payments".to_owned()],
                repo: Some(REPO.to_owned()),
            },
            MemoryProduct {
                id: world.other_product,
                name: "q".to_owned(),
                risk_areas: vec![],
                repo: Some("acme/other".to_owned()),
            },
        ]
    );
    assert_eq!(
        memory_products(&app.pool, world.beta.workspace)
            .await
            .unwrap()
            .len(),
        1
    );
}
