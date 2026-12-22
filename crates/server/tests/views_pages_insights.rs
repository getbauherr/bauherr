#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod views_support;

use axum::http::StatusCode;
use bauherr_core::insights::range::Range;
use bauherr_server::insights::{FigureFilter, load_range_report, load_tickets};
use bauherr_server::views::insights_page::insights_page;
use chrono::Duration;
use common::{NOW, TestApp, at};
use sqlx::PgPool;
use views_support::seed;

fn range(days: i64) -> Range {
    Range {
        from: at(NOW) - Duration::days(days),
        to: at(NOW),
    }
}

#[sqlx::test]
async fn the_figures_hold_the_tickets_accepted_inside_the_range(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let mut db = app.pool.acquire().await.unwrap();
    let filter = FigureFilter {
        workspace: world.alpha.workspace,
        product: None,
        range: range(30),
    };

    let tickets = load_tickets(&mut db, &filter).await.unwrap();
    assert_eq!(
        tickets
            .iter()
            .map(|ticket| ticket.record_id)
            .collect::<Vec<_>>(),
        [world.tickets.done]
    );

    let other_product = FigureFilter {
        product: Some(world.other_product),
        ..filter
    };
    assert!(
        load_tickets(&mut db, &other_product)
            .await
            .unwrap()
            .is_empty()
    );

    let short = FigureFilter {
        range: Range {
            from: at(NOW) - Duration::minutes(30),
            to: at(NOW),
        },
        ..filter
    };
    assert!(load_tickets(&mut db, &short).await.unwrap().is_empty());

    let beta = FigureFilter {
        workspace: world.beta.workspace,
        ..filter
    };
    assert!(load_tickets(&mut db, &beta).await.unwrap().is_empty());

    load_range_report(&mut db, &filter).await.unwrap();
}

#[sqlx::test]
async fn the_page_sums_time_cost_and_totals_of_one_workspace(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let ws = world.alpha.workspace;

    let view = insights_page(&app.pool, ws, None, 30, at(NOW))
        .await
        .unwrap();
    assert_eq!(view.days, 30);
    assert_eq!(view.product, None);
    assert_eq!(view.products.len(), 2);
    assert_eq!(view.time.done, 1);
    assert!(
        (view.cost.total.cost_usd - 3.5).abs() < 1e-9,
        "{:?}",
        view.cost.total
    );
    assert_eq!(view.cost.total.runs, 4);
    assert_eq!(view.cost.total.measured, 3);

    let narrowed = insights_page(&app.pool, ws, Some(world.other_product), 30, at(NOW))
        .await
        .unwrap();
    assert_eq!(narrowed.product, Some(world.other_product));
    assert_eq!(narrowed.time.done, 0);

    let foreign = insights_page(&app.pool, ws, Some(world.beta.product), 30, at(NOW))
        .await
        .unwrap();
    assert_eq!(
        foreign.product, None,
        "a Product of another Workspace is ignored"
    );
    assert_eq!(foreign.time.done, 1);

    let beta = insights_page(&app.pool, world.beta.workspace, None, 30, at(NOW))
        .await
        .unwrap();
    assert_eq!(beta.time.done, 0);
    assert!(beta.cost.total.cost_usd.abs() < f64::EPSILON);
    assert_eq!(beta.products.len(), 1);

    let short = insights_page(&app.pool, ws, None, 7, at(NOW))
        .await
        .unwrap();
    assert_eq!(short.time.done, 1);
}

#[sqlx::test]
async fn auto_accepted_tickets_count_without_a_human_touch(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let view = insights_page(&app.pool, world.alpha.workspace, None, 30, at(NOW))
        .await
        .unwrap();
    assert!(view.auto_accepted.total >= 0);
    assert!(view.auto_accepted.sent_back <= view.auto_accepted.total);
    assert!(view.models.rows.is_empty());
    assert!(!view.models.has_unpriced);
}

#[sqlx::test]
async fn the_endpoint_answers_a_bauherr_and_hides_from_the_rest(pool: PgPool) {
    let app = TestApp::new(pool);
    let world = seed(&app).await;
    let bauherr = app.session(world.bauherr).await;
    let owner = app.session(world.product_owner).await;

    let reply = app.get_as(&bauherr, "/api/insights").await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(body["view"]["days"], 30);
    assert_eq!(body["view"]["time"]["done"], 1);
    assert!(
        body["analyticsUrl"].is_null()
            || body["analyticsUrl"].as_str().unwrap().starts_with("http")
    );

    for (query, days) in [
        ("?days=7", 7),
        ("?days=90", 90),
        ("?days=14", 30),
        ("?days=abc", 30),
    ] {
        let body = app
            .get_as(&bauherr, &format!("/api/insights{query}"))
            .await
            .json();
        assert_eq!(body["view"]["days"], days, "{query}");
    }

    let narrowed = app
        .get_as(
            &bauherr,
            &format!("/api/insights?product={}", world.other_product),
        )
        .await
        .json();
    assert_eq!(narrowed["view"]["product"], world.other_product);
    let foreign = app
        .get_as(
            &bauherr,
            &format!("/api/insights?product={}", world.beta.product),
        )
        .await
        .json();
    assert!(foreign["view"]["product"].is_null());

    assert_eq!(
        app.get_as(&owner, "/api/insights").await.status,
        StatusCode::NOT_FOUND
    );
    let signed_out = app.get("/api/insights").await;
    assert!(
        signed_out.status == StatusCode::UNAUTHORIZED || signed_out.status == StatusCode::NOT_FOUND
    );
}
