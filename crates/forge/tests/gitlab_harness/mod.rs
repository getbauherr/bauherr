#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bauherr_forge::gitlab::{Gitlab, GitlabConfig};
use bauherr_forge::http::{Options, Seams, Shared};
use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

pub const P: &str = "/projects/g%2Fp";

pub fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/tests/fixtures/gitlab/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub fn json(body: impl Into<Value>) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body.into())
}

pub fn status(code: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(code).set_body_string(body)
}

pub fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 30, h, m, s).unwrap()
}

pub fn on_day(d: u32, h: u32, m: u32, s: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, d, h, m, s).unwrap()
}

pub fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 0, 0, 0).unwrap()
}

#[derive(Debug, Clone)]
pub struct Call {
    pub method: String,
    pub path: String,
    pub body: Option<Value>,
    pub token: Option<String>,
}

impl Call {
    pub fn is(&self, method: &str, path: &str) -> bool {
        self.method == method && self.path == path
    }
}

pub type Sleeps = Arc<Mutex<Vec<u64>>>;

pub struct Rig {
    pub server: MockServer,
    pub gl: Gitlab,
    pub sleeps: Sleeps,
}

/// The URL a handler sees: path and query below the API root.
fn below_api(request: &Request, root: &str) -> String {
    let path = request.url.path();
    let path = path.strip_prefix(root).unwrap_or(path);
    match request.url.query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_owned(),
    }
}

impl Rig {
    pub async fn new<H>(handler: H) -> Self
    where
        H: Fn(&str, &str, Option<Value>) -> ResponseTemplate + Send + Sync + 'static,
    {
        Self::with_options("", Options::default(), handler).await
    }

    /// `prefix` is a path below the origin, as a self-hosted instance has; a trailing slash is allowed.
    pub async fn with_options<H>(prefix: &str, options: Options, handler: H) -> Self
    where
        H: Fn(&str, &str, Option<Value>) -> ResponseTemplate + Send + Sync + 'static,
    {
        let server = MockServer::start().await;
        let root = format!("{}/api/v4", prefix.trim_end_matches('/'));
        Mock::given(any())
            .respond_with(move |request: &Request| {
                let body = serde_json::from_slice(&request.body).ok();
                handler(request.method.as_str(), &below_api(request, &root), body)
            })
            .mount(&server)
            .await;
        let sleeps = Sleeps::default();
        let seen = Arc::clone(&sleeps);
        let seams = Seams {
            sleep: Arc::new(move |d: Duration| {
                seen.lock()
                    .unwrap()
                    .push(u64::try_from(d.as_millis()).unwrap());
                Box::pin(async {})
            }),
            random: || 1.0,
            now: fixed_now,
        };
        let gl = Gitlab::new(
            GitlabConfig {
                base_url: Some(format!("{}{prefix}", server.uri())),
                token: "tok".to_owned(),
                options: Options { seams, ..options },
            },
            Arc::new(Shared::default()),
        );
        Self { server, gl, sleeps }
    }

    /// The API root of this server, for absolute `Link` headers.
    pub fn api(&self) -> String {
        format!("{}/api/v4", self.server.uri())
    }

    pub async fn calls(&self) -> Vec<Call> {
        let requests = self.server.received_requests().await.unwrap();
        requests
            .iter()
            .map(|r| Call {
                method: r.method.to_string(),
                path: below_api(r, "/api/v4"),
                body: serde_json::from_slice(&r.body).ok(),
                token: r
                    .headers
                    .get("private-token")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned),
            })
            .collect()
    }

    pub async fn paths(&self) -> Vec<(String, String)> {
        self.calls()
            .await
            .into_iter()
            .map(|c| (c.method, c.path))
            .collect()
    }

    pub fn sleeps(&self) -> Vec<u64> {
        self.sleeps.lock().unwrap().clone()
    }
}
