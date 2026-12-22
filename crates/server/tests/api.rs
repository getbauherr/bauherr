#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ORIGIN};
use axum::http::{Method, Request, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::routing::{any, get};
use bauherr_server::api::extract::{Admin, AgentKey, Bauherr, ProductOwner, Session};
use bauherr_server::api::{csrf, health};
use bauherr_server::jobs;
use chrono::TimeDelta;
use common::{NOW, ORIGIN_URL, Reply, TestApp, at};
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;

struct Dist(PathBuf);

impl Dist {
    fn build(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bauherr-dist-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><title>Bauherr</title>",
        )
        .unwrap();
        std::fs::write(dir.join("assets/app.js"), "console.log('bauherr')").unwrap();
        Self(dir)
    }
}

impl Drop for Dist {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[sqlx::test]
async fn health_names_version_commit_and_start(pool: PgPool) {
    let app = TestApp::with_flags(
        pool,
        &["--bauherr-version", "0.7.0", "--revision", "7e7b712c0ffee"],
    );

    let reply = app.get("/api/health").await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.text(),
        r#"{"ok":true,"version":"0.7.0","commit":"7e7b712","startedAt":"2026-11-19T10:00:00.000Z"}"#
    );
    assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
}

#[sqlx::test]
async fn health_answers_503_with_the_stale_schedules_and_still_the_version(pool: PgPool) {
    let app = TestApp::new(pool);
    let long_ago = at(NOW) - TimeDelta::hours(3);
    jobs::start_schedule(&app.pool, "refresh-prices", long_ago)
        .await
        .unwrap();
    jobs::finish_schedule(&app.pool, "refresh-prices", long_ago, None)
        .await
        .unwrap();

    let reply = app.get("/api/health").await;

    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        reply.json(),
        json!({
            "ok": false,
            "stale": ["refresh-prices"],
            "version": "dev",
            "commit": "unknown",
            "startedAt": "2026-11-19T10:00:00.000Z"
        })
    );
}

#[sqlx::test]
async fn the_health_probe_tells_a_healthy_server_from_a_stale_or_absent_one(pool: PgPool) {
    let app = TestApp::new(pool);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(axum::serve(listener, app.router()).into_future());
    let probe = || async move {
        tokio::task::spawn_blocking(move || health::probe(port))
            .await
            .unwrap()
    };

    assert!(probe().await.unwrap());

    let long_ago = at(NOW) - TimeDelta::hours(3);
    jobs::start_schedule(&app.pool, "refresh-prices", long_ago)
        .await
        .unwrap();
    assert!(!probe().await.unwrap());

    server.abort();
    let _ = server.await;
    assert!(probe().await.is_err());
}

#[sqlx::test]
async fn an_unknown_api_path_is_404_without_a_body_never_the_spa(pool: PgPool) {
    let dist = Dist::build("unknown-api");
    let app = TestApp::with_flags(pool, &["--web-dist", dist.0.to_str().unwrap()]);

    for path in ["/api/nope", "/api/health/deeper", "/api"] {
        let reply = app.get(path).await;
        assert_eq!(
            (reply.status, reply.text()),
            (StatusCode::NOT_FOUND, String::new()),
            "{path}"
        );
    }
    let posted = app.post("/api/nope", &json!({})).await;
    assert_eq!(
        (posted.status, posted.text()),
        (StatusCode::NOT_FOUND, String::new())
    );
}

#[sqlx::test]
async fn the_spa_is_served_for_every_other_path_and_assets_have_a_real_404(pool: PgPool) {
    let dist = Dist::build("spa");
    let app = TestApp::with_flags(pool, &["--web-dist", dist.0.to_str().unwrap()]);

    for path in ["/", "/tickets/12", "/settings/health", "/auth/unknown"] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.text().contains("<title>Bauherr</title>"), "{path}");
        assert!(
            reply.headers[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
    }

    let asset = app.get("/assets/app.js").await;
    assert_eq!(
        (asset.status, asset.text()),
        (StatusCode::OK, "console.log('bauherr')".to_owned())
    );
    let missing = app.get("/assets/gone.js").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(!missing.text().contains("Bauherr"));
}

#[sqlx::test]
async fn an_unsafe_request_needs_the_public_origin_and_a_json_body(pool: PgPool) {
    let app = TestApp::with_flags(pool, &["--public-url", "https://Bauherr.example.com/"]);
    let state = app.state.clone();
    let guarded = Router::new()
        .route("/act", any(|| async { "done" }))
        .layer(from_fn_with_state(state.clone(), csrf::guard))
        .route("/upload", any(|| async { "stored" }))
        .route_layer(from_fn_with_state(state.clone(), csrf::origin_only))
        .with_state(state);
    let own = Some("https://bauherr.example.com");
    let json = Some("application/json");
    let cases = [
        (Method::GET, "/act", None, None, 200),
        (
            Method::HEAD,
            "/act",
            Some("https://evil.example"),
            None,
            200,
        ),
        (Method::POST, "/act", own, json, 200),
        (
            Method::POST,
            "/act",
            own,
            Some("application/json; charset=utf-8"),
            200,
        ),
        (
            Method::PUT,
            "/act",
            Some("HTTPS://BAUHERR.EXAMPLE.COM"),
            json,
            200,
        ),
        (Method::DELETE, "/act", own, json, 200),
        (Method::POST, "/act", None, json, 404),
        (
            Method::POST,
            "/act",
            Some("https://evil.example"),
            json,
            404,
        ),
        (
            Method::POST,
            "/act",
            Some("http://bauherr.example.com"),
            json,
            404,
        ),
        (
            Method::POST,
            "/act",
            Some("https://bauherr.example.com.evil.example"),
            json,
            404,
        ),
        (Method::POST, "/act", Some("null"), json, 404),
        (
            Method::DELETE,
            "/act",
            Some("https://evil.example"),
            json,
            404,
        ),
        (Method::POST, "/act", own, None, 415),
        (Method::POST, "/act", own, Some("text/plain"), 415),
        (
            Method::POST,
            "/act",
            own,
            Some("application/x-www-form-urlencoded"),
            415,
        ),
        (
            Method::POST,
            "/act",
            own,
            Some("multipart/form-data; boundary=x"),
            415,
        ),
        (Method::POST, "/upload", own, Some("image/png"), 200),
        (Method::POST, "/upload", own, None, 200),
        (
            Method::POST,
            "/upload",
            Some("https://evil.example"),
            Some("image/png"),
            404,
        ),
        (Method::POST, "/upload", None, Some("image/png"), 404),
    ];
    for (method, path, origin, content_type, status) in cases {
        let mut request = Request::builder().method(method.clone()).uri(path);
        if let Some(origin) = origin {
            request = request.header(ORIGIN, origin);
        }
        if let Some(content_type) = content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        let request = request.body(Body::from("{}")).unwrap();
        let reply = Reply::of(guarded.clone().oneshot(request).await.unwrap()).await;
        assert_eq!(
            reply.status.as_u16(),
            status,
            "{method} {path} origin {origin:?} type {content_type:?}"
        );
        match status {
            404 => assert_eq!(reply.text(), ""),
            415 => assert_eq!(
                reply.json(),
                json!({ "error": "Send the request as application/json." })
            ),
            _ => {}
        }
    }
}

#[sqlx::test]
async fn the_harness_posts_like_the_spa_and_passes_the_guard(pool: PgPool) {
    let app = TestApp::new(pool);
    let guarded = Router::new()
        .route("/act", any(|| async { "done" }))
        .layer(from_fn_with_state(app.state.clone(), csrf::guard))
        .with_state(app.state.clone());
    let request = Request::post("/act")
        .header(ORIGIN, ORIGIN_URL)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(
        guarded.oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn every_extractor_refuses_until_auth_is_built(pool: PgPool) {
    let app = TestApp::new(pool);
    let routes = Router::new()
        .route("/session", get(|_: Session| async {}))
        .route("/product-owner", get(|_: ProductOwner| async {}))
        .route("/bauherr", get(|_: Bauherr| async {}))
        .route("/admin", get(|_: Admin| async {}))
        .route("/agent", get(|_: AgentKey| async {}))
        .with_state(app.state.clone());
    let cases = [
        ("/session", 401, r#"{"error":"Sign in first."}"#),
        ("/product-owner", 404, ""),
        ("/bauherr", 404, ""),
        ("/admin", 404, ""),
        ("/agent", 401, r#"{"error":"Sign in first."}"#),
    ];
    for (path, status, body) in cases {
        let request = Request::get(path).body(Body::empty()).unwrap();
        let reply = Reply::of(routes.clone().oneshot(request).await.unwrap()).await;
        assert_eq!(
            (reply.status.as_u16(), reply.text().as_str()),
            (status, body),
            "{path}"
        );
    }
}
