#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use bauherr_server::views::request_access::request_scope;
use bauherr_server::views::request_list::{request_counts, request_page};
use bauherr_server::views::request_status::{RequestFilter, Viewer};
use bauherr_server::views::rows::{History, RowFilter};
use common::TestApp;
use serde_json::Value;
use sqlx::PgPool;
use views_support::{Seeded, Spec, record, seed};

fn ids(list: &Value) -> Vec<i64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|row| row["row"]["recordId"].as_i64().unwrap())
        .collect()
}

fn viewer(logins: &[&str], sent: &[i64]) -> Viewer {
    Viewer {
        forge_logins: logins.iter().map(|login| (*login).to_owned()).collect(),
        sent_record_ids: sent.to_vec(),
    }
}

fn filter(world: &Seeded) -> RowFilter {
    let mut filter =
        RowFilter::new(world.alpha.workspace, common::at(common::NOW)).product(world.alpha.product);
    filter.history = History::All;
    filter
}

#[sqlx::test]
async fn the_counts_split_the_product_into_open_live_and_closed(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let t = world.tickets;

    let counts = request_counts(&app.pool, &filter(&world), &viewer(&[], &[]))
        .await
        .unwrap();
    assert!(
        counts.open >= 1 && counts.live >= 1 && counts.closed >= 2,
        "{counts:?}"
    );
    assert_eq!(counts.mine, 0);

    let mine = request_counts(&app.pool, &filter(&world), &viewer(&[], &[t.building]))
        .await
        .unwrap();
    assert_eq!(mine.mine, 1, "a request the viewer sent is theirs");
}

#[sqlx::test]
async fn a_page_lists_one_filter_newest_first_and_cuts_at_the_limit(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let nobody = viewer(&[], &[]);
    let filter = filter(&world);

    let all = request_page(&app.pool, &filter, &nobody, RequestFilter::Open, None, 100)
        .await
        .unwrap();
    assert!(all.cursor.is_none(), "a short page has no cursor");
    assert!(!all.rows.is_empty());
    let stamps: Vec<_> = all.rows.iter().map(|row| row.changed_at).collect();
    assert!(stamps.windows(2).all(|pair| pair[0] >= pair[1]));

    let first = request_page(&app.pool, &filter, &nobody, RequestFilter::Open, None, 1)
        .await
        .unwrap();
    assert_eq!(first.rows.len(), 1);
    let cursor = first.cursor.expect("a full page carries a cursor");
    let after = (cursor.instant().unwrap(), cursor.id);
    let rest = request_page(
        &app.pool,
        &filter,
        &nobody,
        RequestFilter::Open,
        Some(after),
        100,
    )
    .await
    .unwrap();
    assert_eq!(rest.rows.len() + 1, all.rows.len());
    assert_ne!(rest.rows[0].record_id, first.rows[0].record_id);
}

#[sqlx::test]
async fn more_pages_through_the_list_by_cursor(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let cookie = app.session(world.bauherr).await;
    let product = world.alpha.product;
    let cursor = "%7B%22changedAt%22%3A%222026-11-19T11%3A00%3A00.000Z%22%2C%22id%22%3A1%7D";

    let reply = app
        .get_as(
            &cookie,
            &format!("/api/requests/more?product={product}&show=open&limit=1&cursor={cursor}"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(ids(&body["list"]).len(), 1);
    assert!(body["cursor"]["id"].as_i64().unwrap() >= 1);

    let owner = app.session(world.product_owner).await;
    let foreign = app
        .get_as(
            &owner,
            &format!(
                "/api/requests/more?product={}&show=open&cursor={cursor}",
                world.other_product
            ),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
}
#[sqlx::test]
async fn a_request_belongs_to_its_workspace_and_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let scope = request_scope(&app.pool, world.tickets.building)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (scope.workspace, scope.product),
        (world.alpha.workspace, world.alpha.product)
    );
    assert!(request_scope(&app.pool, 999_999).await.unwrap().is_none());
}

#[sqlx::test]
async fn the_portal_lists_the_products_a_bauherr_reads(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let cookie = app.session(world.bauherr).await;

    let reply = app.get_as(&cookie, "/api/requests").await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(body["products"].as_array().unwrap().len(), 2);
    assert_eq!(body["show"], "open");
    assert_eq!(body["staff"], true);
    assert!(body["counts"]["open"].as_i64().unwrap() >= 1);
    assert!(!ids(&body["list"]).is_empty());

    let other = app
        .get_as(
            &cookie,
            &format!("/api/requests?product={}", world.other_product),
        )
        .await
        .json();
    assert_eq!(other["product"]["id"], world.other_product);
    assert_eq!(ids(&other["list"]), [world.tickets.other_product]);

    let closed = app
        .get_as(&cookie, "/api/requests?show=closed")
        .await
        .json();
    assert_eq!(closed["show"], "closed");
    let listed = ids(&closed["list"]);
    assert!(listed.contains(&world.tickets.closed));
    assert!(!listed.contains(&world.tickets.building));
}

#[sqlx::test]
async fn a_product_owner_reads_only_the_assigned_product(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let cookie = app.session(world.product_owner).await;

    let body = app.get_as(&cookie, "/api/requests").await.json();
    let products = body["products"].as_array().unwrap();
    assert_eq!(products.len(), 1);
    assert_eq!(products[0]["id"], world.alpha.product);
    assert_eq!(body["staff"], false);

    let foreign = app
        .get_as(
            &cookie,
            &format!("/api/requests?product={}", world.other_product),
        )
        .await
        .json();
    assert_eq!(
        foreign["product"]["id"], world.alpha.product,
        "an unassigned choice falls back"
    );
}

#[sqlx::test]
async fn nobody_signed_out_reads_anything(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    for path in [
        "/api/requests".to_owned(),
        "/api/requests/more".to_owned(),
        "/api/requests/new".to_owned(),
        "/api/requests/1".to_owned(),
        format!("/api/requests/records/{}", world.tickets.building),
    ] {
        let reply = app.get(&path).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[sqlx::test]
async fn more_needs_a_product_a_filter_and_a_cursor(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let cookie = app.session(world.bauherr).await;
    let product = world.alpha.product;

    for query in [
        String::new(),
        format!("?product={product}"),
        format!("?product={product}&show=open"),
        format!("?product={product}&show=open&cursor=nonsense"),
        "?product=999999&show=open&cursor=2026-11-19T10:00:00Z_5".to_owned(),
    ] {
        let reply = app
            .get_as(&cookie, &format!("/api/requests/more{query}"))
            .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{query}");
    }
}

#[sqlx::test]
async fn the_story_of_a_request_follows_the_log(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let owner = app.session(world.product_owner).await;
    let path = |id: i64| format!("/api/requests/records/{id}");

    let reply = app.get_as(&owner, &path(world.tickets.done)).await;
    assert_eq!(reply.status, StatusCode::OK);
    let story = reply.json();
    assert_eq!(story["recordId"], world.tickets.done);
    let kinds: Vec<&str> = story["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"sent") && kinds.contains(&"ready"),
        "{kinds:?}"
    );
    let closed = app.get_as(&owner, &path(world.tickets.closed)).await.json();
    let kinds: Vec<&str> = closed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"closed"), "{kinds:?}");

    let building = app.get_as(&owner, &path(world.tickets.building)).await;
    assert_eq!(building.status, StatusCode::OK);

    let missing = app.get_as(&owner, &path(999_999)).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(missing.text().is_empty(), "no access is an empty 404");
}

#[sqlx::test]
async fn a_request_of_another_product_or_workspace_is_not_found(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let owner = app.session(world.product_owner).await;

    let other_product = app
        .get_as(
            &owner,
            &format!("/api/requests/records/{}", world.tickets.other_product),
        )
        .await;
    assert_eq!(other_product.status, StatusCode::NOT_FOUND);

    let beta = app
        .get_as(
            &owner,
            &format!("/api/requests/records/{}", world.beta_ticket),
        )
        .await;
    assert_eq!(beta.status, StatusCode::NOT_FOUND);

    let bauherr = app.session(world.bauherr).await;
    let beta = app
        .get_as(
            &bauherr,
            &format!("/api/requests/records/{}", world.beta_ticket),
        )
        .await;
    assert_eq!(beta.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn a_second_workspace_never_shows_in_a_list(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let extra = record(&app.pool, &world.beta, Spec::new(7, "build", "agents")).await;
    let cookie = app.session(world.bauherr).await;

    for show in ["open", "live", "closed", "mine"] {
        let body = app
            .get_as(&cookie, &format!("/api/requests?show={show}"))
            .await
            .json();
        let listed = ids(&body["list"]);
        assert!(!listed.contains(&world.beta_ticket), "{show}");
        assert!(!listed.contains(&extra), "{show}");
    }
}
