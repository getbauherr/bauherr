//! Shared HTTP kit of the GitHub and GitLab drivers: timeout, retries, rate limits, `ETag` cache, budgets, pagination.

mod budget;
mod etag;
mod retry;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::HeaderMap;
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::types::{Budget, ForgeError, ForgeKind, Result};

pub use retry::{MAX_WAIT_MS, Seams, SleepFn};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RETRIES: u32 = 3;

/// The per-driver part of a request: base url, headers and whether answers are cached by `ETag`.
#[async_trait]
pub trait Dialect: Send + Sync {
    fn kind(&self) -> ForgeKind;
    /// Url every relative path is appended to.
    fn base(&self) -> &str;
    fn etag(&self) -> bool;
    /// Authentication and fixed headers; `accept` here is the default of every call.
    async fn headers(&self) -> Result<Vec<(&'static str, String)>>;
}

/// State shared by all connections of a process: the `ETag` cache and the budgets by key.
#[derive(Default)]
pub struct Shared {
    etags: Mutex<etag::EtagCache>,
    budgets: budget::Budgets,
}

#[derive(Clone)]
pub struct Options {
    pub timeout: Duration,
    pub max_retries: u32,
    /// Where the rate-limit budget of this connection is kept in `Shared`.
    pub budget_key: Option<String>,
    pub seams: Seams,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout: TIMEOUT,
            max_retries: MAX_RETRIES,
            budget_key: None,
            seams: Seams::default(),
        }
    }
}

/// One request: method, path (relative to the base, or an absolute url), optional JSON body.
#[derive(Debug, Clone)]
pub struct Call {
    method: Method,
    path: String,
    body: Option<Value>,
    idempotent: bool,
    accept: Option<String>,
}

impl Call {
    fn new(method: Method, path: &str) -> Self {
        let idempotent = method == Method::GET;
        Self {
            method,
            path: path.to_owned(),
            body: None,
            idempotent,
            accept: None,
        }
    }

    #[must_use]
    pub fn get(path: &str) -> Self {
        Self::new(Method::GET, path)
    }

    #[must_use]
    pub fn post(path: &str, body: Value) -> Self {
        Self::new(Method::POST, path).body(body)
    }

    #[must_use]
    pub fn put(path: &str, body: Value) -> Self {
        Self::new(Method::PUT, path).body(body)
    }

    #[must_use]
    pub fn patch(path: &str, body: Value) -> Self {
        Self::new(Method::PATCH, path).body(body)
    }

    #[must_use]
    pub fn delete(path: &str) -> Self {
        Self::new(Method::DELETE, path)
    }

    #[must_use]
    pub fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    /// Marks a write as safe to repeat: 5xx answers and network errors are retried.
    #[must_use]
    pub fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }

    #[must_use]
    pub fn accept(mut self, mime: &str) -> Self {
        self.accept = Some(mime.to_owned());
        self
    }
}

/// A 2xx answer. A 304 served from the cache reads as 200 with the stored body and `link`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub link: Option<String>,
    pub body: String,
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: String,
}

pub struct Http {
    dialect: Arc<dyn Dialect>,
    shared: Arc<Shared>,
    options: Options,
    client: reqwest::Client,
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// The `rel="next"` target of a `Link` header.
fn next_link(link: &str) -> Option<&str> {
    let mut rest = link;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let end = after.find('>')?;
        let tail = &after[end + 1..];
        let is_next = tail
            .strip_prefix(';')
            .is_some_and(|t| t.trim_start().starts_with("rel=\"next\""));
        if end > 0 && is_next {
            return Some(&after[..end]);
        }
        rest = tail;
    }
    None
}

fn same_origin_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let same = attempt.previous().last().is_some_and(|from| {
            from.scheme() == attempt.url().scheme()
                && from.host_str() == attempt.url().host_str()
                && from.port_or_known_default() == attempt.url().port_or_known_default()
        });
        if same && attempt.previous().len() < 10 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

impl Http {
    #[must_use]
    pub fn new(dialect: Arc<dyn Dialect>, shared: Arc<Shared>, options: Options) -> Self {
        Self {
            dialect,
            shared,
            options,
            client: reqwest::Client::builder()
                .redirect(same_origin_redirects())
                .build()
                .unwrap_or_default(),
        }
    }

    /// The budget of this connection as last reported; `None` without a key or before the first answer stating one.
    #[must_use]
    pub fn budget(&self) -> Option<Budget> {
        self.shared.budgets.get(self.options.budget_key.as_deref()?)
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http") {
            path.to_owned()
        } else {
            format!("{}{path}", self.dialect.base())
        }
    }

    fn transport_error(&self, call: &Call, url: &str, error: reqwest::Error) -> ForgeError {
        if error.is_timeout() {
            let host = Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            return ForgeError::Transient {
                message: format!(
                    "{host} request timed out after {}s",
                    self.options.timeout.as_secs_f64()
                ),
                status: None,
            };
        }
        ForgeError::Transient {
            message: format!(
                "{} {} {}: {}",
                self.dialect.kind(),
                call.method,
                call.path,
                error.without_url()
            ),
            status: None,
        }
    }

    async fn attempt(
        &self,
        call: &Call,
        url: &str,
        headers: &[(&'static str, String)],
    ) -> std::result::Result<Reply, reqwest::Error> {
        let mut request = self
            .client
            .request(call.method.clone(), url)
            .timeout(self.options.timeout);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        if let Some(body) = &call.body {
            request = request.header("content-type", "application/json");
            request = request.body(body.to_string());
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.text().await?;
        Ok(Reply {
            status,
            headers,
            body,
        })
    }

    async fn sleep(&self, ms: u64) {
        (self.options.seams.sleep)(Duration::from_millis(ms)).await;
    }

    async fn deliver(
        &self,
        call: &Call,
        url: &str,
        headers: &[(&'static str, String)],
    ) -> Result<Reply> {
        let seams = &self.options.seams;
        let max = self.options.max_retries;
        for attempt in 0.. {
            let reply = match self.attempt(call, url, headers).await {
                Ok(reply) => reply,
                Err(error) if attempt < max && call.idempotent && !error.is_builder() => {
                    self.sleep(retry::backoff_ms(attempt, (seams.random)()))
                        .await;
                    continue;
                }
                Err(error) => return Err(self.transport_error(call, url, error)),
            };
            if let Some(key) = &self.options.budget_key {
                self.shared.budgets.note(key, &reply.headers, (seams.now)());
            }
            let Some(delay) = retry::delay_before(
                reply.status,
                &reply.headers,
                call.idempotent,
                attempt,
                seams,
            ) else {
                return Ok(reply);
            };
            let too_long = delay.wait_ms > MAX_WAIT_MS;
            if delay.limited && too_long {
                let wait = i64::try_from(delay.wait_ms).unwrap_or(i64::MAX);
                return Err(ForgeError::rate_limited(
                    self.dialect.kind(),
                    call.method.as_str(),
                    &call.path,
                    reply.status,
                    delay.wait_ms,
                    (seams.now)() + chrono::Duration::milliseconds(wait),
                ));
            }
            if too_long || attempt >= max {
                return Ok(reply);
            }
            self.sleep(delay.wait_ms).await;
        }
        unreachable!("the loop returns")
    }

    /// Sends one call with the retry rules; a non-2xx final answer is an error.
    pub async fn send(&self, call: Call) -> Result<Answer> {
        let url = self.url(&call.path);
        let mut headers = self.dialect.headers().await?;
        if let Some(accept) = &call.accept {
            headers.retain(|(name, _)| *name != "accept");
            headers.push(("accept", accept.clone()));
        }
        let cache_key = (self.dialect.etag() && call.method == Method::GET && call.body.is_none())
            .then(|| {
                let find = |n: &str| {
                    headers
                        .iter()
                        .find(|(h, _)| *h == n)
                        .map(|(_, v)| v.as_str())
                };
                let token =
                    find("authorization").map_or("", |v| v.strip_prefix("Bearer ").unwrap_or(v));
                etag::key(token, find("accept").unwrap_or(""), &url)
            });
        let cached = cache_key.as_deref().and_then(|k| {
            self.shared
                .etags
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(k)
        });
        if let Some(entry) = &cached {
            headers.push(("if-none-match", entry.etag.clone()));
        }
        let reply = self.deliver(&call, &url, &headers).await?;
        if reply.status == 304
            && let Some(entry) = cached
        {
            return Ok(Answer {
                status: 200,
                link: entry.link,
                body: entry.body,
            });
        }
        if !(200..300).contains(&reply.status) {
            return Err(ForgeError::from_status(
                self.dialect.kind(),
                call.method.as_str(),
                &call.path,
                reply.status,
                &reply.body,
            ));
        }
        let link = header_text(&reply.headers, "link");
        if let (Some(key), Some(etag)) = (cache_key, header_text(&reply.headers, "etag"))
            && header_text(&reply.headers, "content-type").is_some_and(|c| c.contains("json"))
        {
            self.shared
                .etags
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .store(&key, etag, link.clone(), reply.body.clone());
        }
        Ok(Answer {
            status: reply.status,
            link,
            body: reply.body,
        })
    }

    fn unreadable(&self, call_method: &str, path: &str, error: &serde_json::Error) -> ForgeError {
        ForgeError::Unexpected {
            message: format!(
                "{} {call_method} {path}: unreadable answer: {error}",
                self.dialect.kind()
            ),
        }
    }

    /// Sends the call and decodes the body; no body (204, empty 200) decodes as `null`.
    pub async fn json<T: DeserializeOwned>(&self, call: Call) -> Result<T> {
        let (method, path) = (call.method.clone(), call.path.clone());
        let answer = self.send(call).await?;
        let text = if answer.body.trim().is_empty() {
            "null"
        } else {
            &answer.body
        };
        serde_json::from_str(text).map_err(|e| self.unreadable(method.as_str(), &path, &e))
    }

    /// Reads every page of a listing by `Link` `rel="next"`. `key` names the array inside a page that is an object.
    /// A next page on another origin than the base is `Unexpected` and is not requested.
    pub async fn pages<T: DeserializeOwned>(
        &self,
        path: &str,
        key: Option<&str>,
    ) -> Result<Vec<T>> {
        let base = Url::parse(self.dialect.base()).ok();
        let mut out = Vec::new();
        let mut next = path.to_owned();
        loop {
            let answer = self.send(Call::get(&next)).await?;
            let page: Value = serde_json::from_str(&answer.body)
                .map_err(|e| self.unreadable("GET", &next, &e))?;
            let items = match key {
                Some(key) => page.get(key).cloned().unwrap_or(Value::Null),
                None => page,
            };
            let items: Vec<T> = if items.is_null() {
                Vec::new()
            } else {
                serde_json::from_value(items).map_err(|e| self.unreadable("GET", &next, &e))?
            };
            out.extend(items);
            let Some(target) = answer.link.as_deref().and_then(next_link) else {
                return Ok(out);
            };
            let resolved = base
                .as_ref()
                .map_or_else(|| Url::parse(target), |b| b.join(target));
            let resolved = resolved.map_err(|e| ForgeError::Unexpected {
                message: format!("{} GET {path}: bad Link {target}: {e}", self.dialect.kind()),
            })?;
            if base
                .as_ref()
                .is_some_and(|b| b.origin() != resolved.origin())
            {
                return Err(ForgeError::Unexpected {
                    message: format!(
                        "{} GET {path}: refusing to follow a Link to another origin: {}",
                        self.dialect.kind(),
                        resolved.origin().ascii_serialization()
                    ),
                });
            }
            next = resolved.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_link_picks_rel_next() {
        let link =
            "<https://api.test/p2?after=abc>; rel=\"next\", <https://api.test/p9>; rel=\"last\"";
        assert_eq!(next_link(link), Some("https://api.test/p2?after=abc"));
        assert_eq!(next_link("<https://api.test/p9>; rel=\"last\""), None);
        assert_eq!(
            next_link("<https://api.test/p1>; rel=\"prev\", <https://api.test/p3>;rel=\"next\""),
            Some("https://api.test/p3")
        );
        assert_eq!(next_link(""), None);
    }
}
