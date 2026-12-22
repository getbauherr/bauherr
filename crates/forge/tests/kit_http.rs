#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bauherr_forge::ForgeError;
use bauherr_forge::http::{Call, Http, Options, Shared};
use common::{dialect, http, options, recording};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn cached(base: &str, token: &str, shared: &Arc<Shared>) -> Http {
    let (seams, _) = recording();
    Http::new(
        dialect(base, token, true),
        Arc::clone(shared),
        options(seams),
    )
}

fn no_conditional(request: &Request) -> bool {
    !request.headers.contains_key("if-none-match")
}

#[tokio::test]
async fn etag_is_sent_back_and_a_304_is_answered_from_the_stored_body() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .and(no_conditional)
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "W/\"v1\"")
                .insert_header("content-type", "application/json")
                .insert_header("link", "<https://api.github.com/p2>; rel=\"last\"")
                .set_body_raw("[{\"n\":1}]", "application/json"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .and(header("if-none-match", "W/\"v1\""))
        .respond_with(ResponseTemplate::new(304))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .and(header("if-none-match", "W/\"v1\""))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "W/\"v2\"")
                .insert_header("content-type", "application/json")
                .set_body_raw("[{\"n\":2}]", "application/json"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/c"))
        .and(header("if-none-match", "W/\"v2\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    let shared = Arc::new(Shared::default());
    let first: Value = cached(&server.uri(), "etag-test", &shared)
        .json(Call::get("/c"))
        .await
        .unwrap();
    assert_eq!(first, json!([{"n": 1}]));
    let again = cached(&server.uri(), "etag-test", &shared)
        .send(Call::get("/c"))
        .await
        .unwrap();
    assert_eq!((again.status, again.body.as_str()), (200, "[{\"n\":1}]"));
    assert!(again.link.unwrap().contains("rel=\"last\""));
    let refreshed: Value = cached(&server.uri(), "etag-test", &shared)
        .json(Call::get("/c"))
        .await
        .unwrap();
    assert_eq!(refreshed, json!([{"n": 2}]));
    let stored: Value = cached(&server.uri(), "etag-test", &shared)
        .json(Call::get("/c"))
        .await
        .unwrap();
    assert_eq!(stored, json!([{"n": 2}]));
}

#[tokio::test]
async fn tokens_do_not_share_entries_and_writes_are_never_conditional() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"same\"")
                .insert_header("content-type", "application/json")
                .set_body_raw("{}", "application/json"),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
        .mount(&server)
        .await;
    let shared = Arc::new(Shared::default());
    cached(&server.uri(), "token-a", &shared)
        .send(Call::get("/s"))
        .await
        .unwrap();
    cached(&server.uri(), "token-b", &shared)
        .send(Call::get("/s"))
        .await
        .unwrap();
    cached(&server.uri(), "token-a", &shared)
        .send(Call::post("/s", json!({})))
        .await
        .unwrap();
    let seen: Vec<bool> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.headers.contains_key("if-none-match"))
        .collect();
    assert_eq!(seen, [false, false, false]);
}

#[tokio::test]
async fn an_answer_without_etag_or_json_is_not_cached() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"t\"")
                .set_body_string("plain"),
        )
        .mount(&server)
        .await;
    let shared = Arc::new(Shared::default());
    let h = cached(&server.uri(), "t", &shared);
    h.send(Call::get("/t")).await.unwrap();
    h.send(Call::get("/t")).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|r| !r.headers.contains_key("if-none-match"))
    );
}

#[tokio::test]
async fn pages_follow_link_next() {
    let server = MockServer::start().await;
    let next = format!(
        "<{}/p2?after=abc>; rel=\"next\", <{}/p9>; rel=\"last\"",
        server.uri(),
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/p1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("link", next.as_str())
                .set_body_json(json!([1])),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/p2"))
        .and(query_param("after", "abc"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([2])))
        .mount(&server)
        .await;
    let numbers: Vec<i64> = http(&server.uri(), Options::default())
        .pages("/p1", None)
        .await
        .unwrap();
    assert_eq!(numbers, [1, 2]);
}

#[tokio::test]
async fn pages_can_read_an_array_inside_an_object() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"repositories": ["a", "b"], "total_count": 2})),
        )
        .mount(&server)
        .await;
    let names: Vec<String> = http(&server.uri(), Options::default())
        .pages("/installation/repositories", Some("repositories"))
        .await
        .unwrap();
    assert_eq!(names, ["a", "b"]);
}

#[tokio::test]
async fn pages_refuse_a_link_to_another_origin() {
    let server = MockServer::start().await;
    let other = MockServer::start().await;
    let next = format!("<{}/steal>; rel=\"next\"", other.uri());
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("link", next.as_str())
                .set_body_json(json!([1])),
        )
        .mount(&server)
        .await;
    let error = http(&server.uri(), Options::default())
        .pages::<i64>("/p1", None)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Unexpected { message } if message.contains("another origin")),
        "{error:?}"
    );
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn bodies_headers_and_empty_answers() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/d"))
        .and(header("content-type", "application/json"))
        .and(body_json(json!({"sub_issue_id": 777})))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/g"))
        .and(header("authorization", "Bearer t"))
        .and(header("accept", "application/vnd.github.raw"))
        .and(header("user-agent", "bauherr"))
        .and(|r: &Request| !r.headers.contains_key("content-type"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let h = http(&server.uri(), Options::default());
    let nothing: Option<Value> = h
        .json(Call::delete("/d").body(json!({"sub_issue_id": 777})))
        .await
        .unwrap();
    assert_eq!(nothing, None);
    let answer = h
        .send(Call::get("/g").accept("application/vnd.github.raw"))
        .await
        .unwrap();
    assert_eq!(answer.body, "");
}

#[tokio::test]
async fn an_undecodable_body_is_unexpected() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&server)
        .await;
    let error = http(&server.uri(), Options::default())
        .json::<Value>(Call::get("/x"))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ForgeError::Unexpected { message } if message.starts_with("GitHub GET /x: unreadable"))
    );
}

#[tokio::test]
async fn a_hanging_server_times_out_with_the_host_in_the_message() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(header_exists("authorization"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let (seams, _) = recording();
    let opts = Options {
        timeout: Duration::from_millis(20),
        max_retries: 0,
        ..options(seams)
    };
    let error = http(&server.uri(), opts)
        .send(Call::get("/x"))
        .await
        .unwrap_err();
    let host = server
        .uri()
        .trim_start_matches("http://")
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        error,
        ForgeError::Transient {
            message: format!("{host} request timed out after 0.02s"),
            status: None
        }
    );
}
