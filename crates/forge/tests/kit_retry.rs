#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use bauherr_forge::http::{Call, Options};
use bauherr_forge::{ForgeError, ForgeKind};
use common::{closed_base, http, options, recording};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn ok() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"ok": true}))
}

async fn once(server: &MockServer, verb: &str, p: &str, answer: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(p))
        .respond_with(answer)
        .up_to_n_times(1)
        .mount(server)
        .await;
}

async fn calls(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

#[tokio::test]
async fn a_502_on_a_read_is_retried_after_the_backoff() {
    let server = MockServer::start().await;
    once(
        &server,
        "GET",
        "/x",
        ResponseTemplate::new(502).set_body_string("bad gateway"),
    )
    .await;
    once(&server, "GET", "/x", ok()).await;
    let (seams, sleeps) = recording();
    let h = http(&server.uri(), options(seams));
    let value: Value = h.json(Call::get("/x")).await.unwrap();
    assert_eq!(value, json!({"ok": true}));
    assert_eq!(calls(&server).await, 2);
    assert_eq!(*sleeps.lock().unwrap(), [500]);
}

#[tokio::test]
async fn a_503_honours_retry_after() {
    let server = MockServer::start().await;
    once(
        &server,
        "GET",
        "/x",
        ResponseTemplate::new(503).insert_header("retry-after", "7"),
    )
    .await;
    once(&server, "GET", "/x", ok()).await;
    let (seams, sleeps) = recording();
    http(&server.uri(), options(seams))
        .send(Call::get("/x"))
        .await
        .unwrap();
    assert_eq!(*sleeps.lock().unwrap(), [7000]);
}

#[tokio::test]
async fn backoff_grows_and_the_last_answer_is_final() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(502).set_body_string("down"))
        .mount(&server)
        .await;
    let (seams, sleeps) = recording();
    let error = http(&server.uri(), options(seams))
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    assert_eq!(calls(&server).await, 4);
    assert_eq!(*sleeps.lock().unwrap(), [500, 1000, 2000]);
    assert_eq!(
        error,
        ForgeError::Transient {
            message: "GitHub GET /x -> 502: down".to_owned(),
            status: Some(502)
        }
    );
}

#[tokio::test]
async fn a_5xx_wait_beyond_the_cap_is_final() {
    let server = MockServer::start().await;
    once(
        &server,
        "GET",
        "/x",
        ResponseTemplate::new(503).insert_header("retry-after", "400"),
    )
    .await;
    let (seams, sleeps) = recording();
    let error = http(&server.uri(), options(seams))
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        ForgeError::Transient {
            status: Some(503),
            ..
        }
    ));
    assert!(sleeps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_network_error_on_a_read_is_retried_up_to_max_retries() {
    let (seams, sleeps) = recording();
    let opts = Options {
        max_retries: 2,
        ..options(seams)
    };
    let error = http(&closed_base(), opts)
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    assert!(matches!(error, ForgeError::Transient { status: None, .. }));
    assert_eq!(*sleeps.lock().unwrap(), [500, 1000]);
}

#[tokio::test]
async fn a_write_that_is_not_idempotent_is_not_retried() {
    let server = MockServer::start().await;
    once(&server, "POST", "/x", ResponseTemplate::new(502)).await;
    once(&server, "POST", "/x", ok()).await;
    let (seams, sleeps) = recording();
    let h = http(&server.uri(), options(seams.clone()));
    let error = h.send(Call::post("/x", json!({}))).await.unwrap_err();
    assert!(matches!(
        error,
        ForgeError::Transient {
            status: Some(502),
            ..
        }
    ));
    assert_eq!(calls(&server).await, 1);
    let down = http(&closed_base(), options(seams));
    assert!(down.send(Call::post("/x", json!({}))).await.is_err());
    assert!(sleeps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_write_declared_idempotent_is_retried() {
    let server = MockServer::start().await;
    once(&server, "PATCH", "/x", ResponseTemplate::new(504)).await;
    once(&server, "PATCH", "/x", ResponseTemplate::new(504)).await;
    once(&server, "PATCH", "/x", ok()).await;
    let (seams, _) = recording();
    let h = http(&server.uri(), options(seams.clone()));
    h.send(Call::patch("/x", json!({})).idempotent())
        .await
        .unwrap();
    assert_eq!(calls(&server).await, 3);
    let (seams, sleeps) = recording();
    let down = http(
        &closed_base(),
        Options {
            max_retries: 2,
            ..options(seams)
        },
    );
    assert!(
        down.send(Call::patch("/x", json!({})).idempotent())
            .await
            .is_err()
    );
    assert_eq!(sleeps.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_rate_limited_write_of_any_kind_is_retried() {
    let server = MockServer::start().await;
    once(
        &server,
        "POST",
        "/x",
        ResponseTemplate::new(429).insert_header("retry-after", "3"),
    )
    .await;
    once(&server, "POST", "/x", ok()).await;
    let (seams, sleeps) = recording();
    http(&server.uri(), options(seams))
        .send(Call::post("/x", json!({})))
        .await
        .unwrap();
    assert_eq!(*sleeps.lock().unwrap(), [3000]);
}

#[tokio::test]
async fn retry_after_on_a_403_is_a_rate_limit_and_a_plain_403_is_final() {
    let server = MockServer::start().await;
    once(
        &server,
        "GET",
        "/a",
        ResponseTemplate::new(403).insert_header("retry-after", "2"),
    )
    .await;
    once(
        &server,
        "GET",
        "/a",
        ResponseTemplate::new(429).insert_header("retry-after", "5"),
    )
    .await;
    once(&server, "GET", "/a", ok()).await;
    once(
        &server,
        "GET",
        "/b",
        ResponseTemplate::new(403).set_body_string("nope"),
    )
    .await;
    let (seams, sleeps) = recording();
    let h = http(&server.uri(), options(seams));
    h.send(Call::get("/a")).await.unwrap();
    assert_eq!(*sleeps.lock().unwrap(), [2000, 5000]);
    let error = h.send(Call::get("/b")).await.unwrap_err();
    assert!(matches!(
        error,
        ForgeError::Unauthorized { status: 403, .. }
    ));
    assert_eq!(calls(&server).await, 4);
}

#[tokio::test]
async fn max_retries_bounds_the_rate_limit_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .mount(&server)
        .await;
    let (seams, _) = recording();
    let opts = Options {
        max_retries: 2,
        ..options(seams)
    };
    let error = http(&server.uri(), opts)
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    assert_eq!(calls(&server).await, 3);
    assert!(matches!(error, ForgeError::Rejected { status: 429, .. }));
}

#[tokio::test]
async fn a_used_up_limit_with_a_far_reset_is_rate_limited_after_one_call() {
    let server = MockServer::start().await;
    let reset = chrono::Utc::now().timestamp() + 3600;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", reset.to_string().as_str()),
        )
        .mount(&server)
        .await;
    let (seams, sleeps) = recording();
    let error = http(&server.uri(), options(seams))
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    let ForgeError::RateLimited {
        reset_at,
        status,
        message,
    } = error
    else {
        panic!("not rate limited: {error:?}");
    };
    assert_eq!(status, 403);
    assert!((reset_at.timestamp() - (reset + 1)).abs() < 5);
    assert!(message.starts_with("GitHub GET /x -> 403: rate limited for "));
    assert_eq!(calls(&server).await, 1);
    assert!(sleeps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_budget_is_kept_per_key_from_the_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ok().insert_header("x-ratelimit-limit", "5000")
                .insert_header("x-ratelimit-remaining", "812")
                .insert_header("x-ratelimit-reset", "1900000000"),
        )
        .mount(&server)
        .await;
    let (seams, _) = recording();
    let keyed = Options {
        budget_key: Some("conn-1".to_owned()),
        ..options(seams.clone())
    };
    let h = http(&server.uri(), keyed);
    assert_eq!(h.budget(), None);
    h.send(Call::get("/x")).await.unwrap();
    let budget = h.budget().unwrap();
    assert_eq!((budget.limit, budget.remaining), (5000, 812));
    assert_eq!(budget.reset_at.unwrap().timestamp(), 1_900_000_000);
    let unkeyed = http(&server.uri(), options(seams));
    unkeyed.send(Call::get("/x")).await.unwrap();
    assert_eq!(unkeyed.budget(), None);
}

#[tokio::test]
async fn gitlab_headers_and_other_resources() {
    let server = MockServer::start().await;
    once(
        &server,
        "GET",
        "/gl",
        ok().insert_header("ratelimit-limit", "600")
            .insert_header("ratelimit-remaining", "599"),
    )
    .await;
    once(
        &server,
        "GET",
        "/search",
        ok().insert_header("x-ratelimit-limit", "30")
            .insert_header("x-ratelimit-remaining", "29")
            .insert_header("x-ratelimit-resource", "search"),
    )
    .await;
    let (seams, _) = recording();
    let keyed = Options {
        budget_key: Some("k".to_owned()),
        ..options(seams)
    };
    let h = http(&server.uri(), keyed);
    h.send(Call::get("/gl")).await.unwrap();
    h.send(Call::get("/search")).await.unwrap();
    let budget = h.budget().unwrap();
    assert_eq!(
        (budget.limit, budget.remaining, budget.reset_at),
        (600, 599, None)
    );
}

#[tokio::test]
async fn status_errors_carry_the_forge_name_method_path_and_detail() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_string("x".repeat(500)))
        .mount(&server)
        .await;
    let (seams, _) = recording();
    let error = http(&server.uri(), options(seams))
        .send(Call::get("/missing"))
        .await
        .unwrap_err();
    let ForgeError::NotFound { message } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(
        *message,
        format!(
            "{} GET /missing -> 404: {}",
            ForgeKind::Github,
            "x".repeat(300)
        )
    );
}
