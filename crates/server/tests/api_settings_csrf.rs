#![allow(clippy::unwrap_used, clippy::expect_used)]

mod api_settings_support;
mod common;

use api_settings_support::{Desk, WRITES};
use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use axum::http::{Request, StatusCode};
use common::{ORIGIN_URL, Reply};
use serde_json::json;
use sqlx::PgPool;

async fn post(desk: &Desk, path: &str, origin: Option<&str>, content_type: &str) -> Reply {
    let mut request = Request::post(path)
        .header(CONTENT_TYPE, content_type)
        .header(COOKIE, &desk.admin_cookie);
    if let Some(origin) = origin {
        request = request.header(ORIGIN, origin);
    }
    desk.app.send(request.body(Body::from("{}")).unwrap()).await
}

#[sqlx::test]
async fn a_foreign_or_missing_origin_answers_404_without_a_body(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    for (path, _) in WRITES {
        for origin in [
            Some("https://evil.example"),
            Some("http://localhost:3001"),
            None,
        ] {
            let reply = post(&desk, path, origin, "application/json").await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path} {origin:?}");
            assert_eq!(reply.text(), "", "{path} {origin:?}");
        }
    }
}

#[sqlx::test]
async fn a_body_that_is_not_json_answers_415_with_the_sentence(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    for (path, _) in WRITES {
        for content_type in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "multipart/form-data",
        ] {
            let reply = post(&desk, path, Some(ORIGIN_URL), content_type).await;
            assert_eq!(
                reply.status,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{path} {content_type}"
            );
            assert_eq!(
                reply.json(),
                json!({"error": "Send the request as application/json."}),
                "{path}"
            );
        }
    }
}

#[sqlx::test]
async fn a_body_that_is_no_object_of_text_is_refused_before_anything_is_written(pool: PgPool) {
    let desk = Desk::seed(pool.clone()).await;
    for body in [
        "[]",
        "{\"name\": 3}",
        "{\"workspaces\": [1]}",
        "not json",
        "",
    ] {
        let request = Request::post("/api/settings/workspace/general")
            .header(ORIGIN, ORIGIN_URL)
            .header(CONTENT_TYPE, "application/json")
            .header(COOKIE, &desk.admin_cookie)
            .body(Body::from(body))
            .unwrap();
        let reply = desk.app.send(request).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(
            reply.json(),
            json!({"error": "Send the form as a JSON object of text."})
        );
    }
    let name: String = sqlx::query_scalar("SELECT name FROM workspaces")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "acme");
}

#[sqlx::test]
async fn a_body_over_one_mebibyte_answers_413(pool: PgPool) {
    let desk = Desk::seed(pool).await;
    let big = json!({"name": "x".repeat(1_100_000)}).to_string();
    let request = Request::post("/api/settings/workspace/general")
        .header(ORIGIN, ORIGIN_URL)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, &desk.admin_cookie)
        .body(Body::from(big))
        .unwrap();
    let reply = desk.app.send(request).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
}
