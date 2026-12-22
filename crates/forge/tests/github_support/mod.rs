#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use bauherr_forge::github::{Auth, Github, GithubConfig};
use bauherr_forge::http::{Options, Seams, Shared};
use serde_json::Value;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

pub struct Call {
    pub method: String,
    pub target: String,
    pub body: Value,
}

pub struct Fixture {
    pub server: MockServer,
    pub github: Github,
}

pub fn json(body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

pub fn status(code: u16) -> ResponseTemplate {
    ResponseTemplate::new(code).set_body_string("no")
}

pub fn no_sleep() -> Seams {
    Seams {
        sleep: Arc::new(|_| Box::pin(async {})),
        ..Seams::default()
    }
}

pub fn options() -> Options {
    Options {
        seams: no_sleep(),
        ..Options::default()
    }
}

pub fn github_at(server: &MockServer, auth: Auth) -> Github {
    Github::new(
        GithubConfig {
            api_url: Some(server.uri()),
            auth,
            options: options(),
        },
        Arc::new(Shared::default()),
    )
}

/// A GitHub whose API answers every request through `reply(method, path and query, body)`.
pub async fn serve(
    reply: impl Fn(&str, &str, &Value) -> ResponseTemplate + Send + Sync + 'static,
) -> Fixture {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(move |request: &Request| {
            let body = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            reply(request.method.as_str(), &target(request), &body)
        })
        .mount(&server)
        .await;
    let github = github_at(&server, Auth::pat("t"));
    Fixture { server, github }
}

fn target(request: &Request) -> String {
    match request.url.query() {
        Some(query) => format!("{}?{query}", request.url.path()),
        None => request.url.path().to_owned(),
    }
}

impl Fixture {
    pub async fn calls(&self) -> Vec<Call> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .map(|r| Call {
                method: r.method.to_string(),
                target: target(r),
                body: serde_json::from_slice(&r.body).unwrap_or(Value::Null),
            })
            .collect()
    }

    /// `METHOD target` of every request in order.
    pub async fn lines(&self) -> Vec<String> {
        self.calls()
            .await
            .iter()
            .map(|c| format!("{} {}", c.method, c.target))
            .collect()
    }
}
