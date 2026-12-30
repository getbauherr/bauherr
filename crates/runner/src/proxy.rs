//! The loopback proxy between the agent and the gateway.
//!
//! The agent only knows `ANTHROPIC_BASE_URL=http://127.0.0.1:<port>`. The proxy forwards every request to the
//! gateway with the Workspace's gateway key and the run headers, and drops the client's own credentials.
//! The first upstream 429 that carries `"budget_exceeded"` cancels [`Proxy::budget`]; from then on the proxy
//! answers every request itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const BUDGET_BODY: &str = r#"{"type":"error","error":{"type":"rate_limit_error","code":"budget_exceeded","message":"budget_exceeded"}}"#;
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
];

#[derive(Debug, Clone)]
pub struct ProxyConfig {
    pub gateway_url: String,
    pub gateway_key: String,
    pub run_id: String,
    pub stage: String,
    /// Sent as `x-bauherr-product` when set; the Runner has no source for it yet.
    pub product: Option<String>,
    /// Sent as `x-bauherr-ticket` when set; the Runner has no source for it yet.
    pub ticket: Option<String>,
}

struct Shared {
    config: ProxyConfig,
    client: reqwest::Client,
    exhausted: AtomicBool,
    budget: CancellationToken,
}

pub struct Proxy {
    /// `http://127.0.0.1:<port>`
    pub url: String,
    /// `127.0.0.1:<port>`
    pub host: String,
    /// Cancelled once the gateway said the Workspace budget is exhausted.
    pub budget: CancellationToken,
    task: JoinHandle<()>,
}

impl Proxy {
    pub async fn start(config: ProxyConfig) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let host = listener.local_addr()?.to_string();
        let budget = CancellationToken::new();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(std::io::Error::other)?;
        let shared = Arc::new(Shared {
            config,
            client,
            exhausted: AtomicBool::new(false),
            budget: budget.clone(),
        });
        let app = Router::new().fallback(forward).with_state(shared);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            url: format!("http://{host}"),
            host,
            budget,
            task,
        })
    }

    /// Stops listening and drops every open connection.
    pub async fn close(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

fn budget_response() -> Response {
    let mut response = Response::new(Body::from(BUDGET_BODY));
    *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn bad_gateway() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::BAD_GATEWAY;
    response
}

fn upstream_headers(config: &ProxyConfig, incoming: &HeaderMap) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in incoming {
        let skip = HOP_BY_HOP.contains(&name.as_str())
            || name == "x-api-key"
            || name == header::AUTHORIZATION;
        if !skip {
            headers.append(name.clone(), value.clone());
        }
    }
    let mut put = |name: &'static str, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(HeaderName::from_static(name), value);
        }
    };
    put("authorization", &format!("Bearer {}", config.gateway_key));
    put("x-bauherr-run", &config.run_id);
    put("x-bauherr-stage", &config.stage);
    if let Some(product) = &config.product {
        put("x-bauherr-product", product);
    }
    if let Some(ticket) = &config.ticket {
        put("x-bauherr-ticket", ticket);
    }
    headers
}

async fn forward(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    if shared.exhausted.load(Ordering::SeqCst) {
        return budget_response();
    }
    let (parts, body) = request.into_parts();
    let base = shared.config.gateway_url.trim_end_matches('/');
    let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    let upstream = shared
        .client
        .request(parts.method, format!("{base}{path}"))
        .headers(upstream_headers(&shared.config, &parts.headers))
        .body(reqwest::Body::wrap_stream(body.into_data_stream()))
        .send()
        .await;
    let Ok(upstream) = upstream else {
        return bad_gateway();
    };
    let status = upstream.status();
    let mut headers = upstream.headers().clone();
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
    let body = if status.is_success() {
        Body::from_stream(upstream.bytes_stream())
    } else {
        let Ok(bytes) = upstream.bytes().await else {
            return bad_gateway();
        };
        let exhausted = status == StatusCode::TOO_MANY_REQUESTS
            && String::from_utf8_lossy(&bytes).contains("\"budget_exceeded\"");
        if exhausted && !shared.exhausted.swap(true, Ordering::SeqCst) {
            shared.budget.cancel();
        }
        Body::from(bytes)
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::routing::any;

    use super::*;

    type Seen = Arc<Mutex<Vec<(HeaderMap, String)>>>;

    async fn stub(status: u16, text: &'static str) -> (String, Seen) {
        let seen: Seen = Arc::default();
        let log = Arc::clone(&seen);
        let app = Router::new().fallback(any(move |request: Request| {
            let log = Arc::clone(&log);
            async move {
                let (parts, body) = request.into_parts();
                let bytes = axum::body::to_bytes(body, usize::MAX)
                    .await
                    .unwrap_or_default();
                log.lock()
                    .unwrap()
                    .push((parts.headers, String::from_utf8_lossy(&bytes).into_owned()));
                Response::builder()
                    .status(status)
                    .body(Body::from(text))
                    .unwrap()
            }
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/gw", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, seen)
    }

    fn config(gateway_url: &str) -> ProxyConfig {
        ProxyConfig {
            gateway_url: gateway_url.to_owned(),
            gateway_key: "REAL".to_owned(),
            run_id: "run-9".to_owned(),
            stage: "build".to_owned(),
            product: Some("p1".to_owned()),
            ticket: Some("t2".to_owned()),
        }
    }

    #[tokio::test]
    async fn injects_key_and_run_headers_drops_client_auth_and_returns_the_body() {
        let (url, seen) = stub(200, "event: message_stop").await;
        let proxy = Proxy::start(config(&url)).await.unwrap();
        let client = reqwest::Client::new();
        let reply = client
            .post(format!("{}/v1/messages", proxy.url))
            .header("x-api-key", "proxy")
            .header("authorization", "Bearer leak")
            .header("content-type", "application/json")
            .body(r#"{"a":1}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 200);
        assert!(reply.text().await.unwrap().contains("message_stop"));
        let (headers, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(headers["authorization"], "Bearer REAL");
        assert_eq!(headers["x-bauherr-run"], "run-9");
        assert_eq!(headers["x-bauherr-stage"], "build");
        assert_eq!(headers["x-bauherr-product"], "p1");
        assert_eq!(headers["x-bauherr-ticket"], "t2");
        assert!(headers.get("x-api-key").is_none());
        assert_eq!(body, r#"{"a":1}"#);
        let url = proxy.url.clone();
        proxy.close().await;
        assert!(
            client
                .get(format!("{url}/v1/messages"))
                .send()
                .await
                .is_err(),
            "the proxy is closed"
        );
    }

    #[tokio::test]
    async fn an_upstream_budget_429_fires_once_and_later_requests_are_answered_locally() {
        let (url, seen) = stub(429, r#"{"error":{"code":"budget_exceeded"}}"#).await;
        let proxy = Proxy::start(config(&url)).await.unwrap();
        let client = reqwest::Client::new();
        for _ in 0..2 {
            let reply = client
                .post(format!("{}/v1/messages", proxy.url))
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), 429);
            assert!(reply.text().await.unwrap().contains("budget_exceeded"));
        }
        assert!(proxy.budget.is_cancelled());
        assert_eq!(
            seen.lock().unwrap().len(),
            1,
            "the second request never reached upstream"
        );
        proxy.close().await;
    }

    #[tokio::test]
    async fn another_429_does_not_end_the_run_and_a_dead_gateway_is_a_502() {
        let (url, _) = stub(429, "slow down").await;
        let proxy = Proxy::start(config(&url)).await.unwrap();
        let client = reqwest::Client::new();
        let reply = client
            .post(format!("{}/x", proxy.url))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 429);
        assert!(!proxy.budget.is_cancelled());
        proxy.close().await;
        let dead = Proxy::start(config("http://127.0.0.1:1")).await.unwrap();
        let reply = client.post(format!("{}/x", dead.url)).send().await.unwrap();
        assert_eq!(reply.status(), 502);
        dead.close().await;
    }
}
