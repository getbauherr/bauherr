#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::future::Future;
use std::hash::{BuildHasher, RandomState};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::header::HeaderMap;

use super::budget::limit_header;

/// Longest wait a call sits out; a rate limit beyond it becomes `ForgeError::RateLimited`.
pub const MAX_WAIT_MS: u64 = 300_000;
const MAX_BACKOFF_MS: u64 = 30_000;
const UNKNOWN_RESET_WAIT_MS: u64 = 60_000;

pub type SleepFn = Arc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Sleep, jitter and clock, replaceable so retry tests run without waiting.
#[derive(Clone)]
pub struct Seams {
    pub sleep: SleepFn,
    pub random: fn() -> f64,
    pub now: fn() -> DateTime<Utc>,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            sleep: Arc::new(|d| Box::pin(tokio::time::sleep(d))),
            random: || (RandomState::new().hash_one(0u8) >> 11) as f64 / (1u64 << 53) as f64,
            now: Utc::now,
        }
    }
}

pub(super) struct Delay {
    pub wait_ms: u64,
    pub limited: bool,
}

/// Exponential backoff with jitter: 250-500 ms, 500-1000 ms, 1-2 s, capped at 30 s.
pub(super) fn backoff_ms(attempt: u32, random: f64) -> u64 {
    let base = 500u64
        .saturating_mul(2u64.saturating_pow(attempt))
        .min(MAX_BACKOFF_MS);
    (base as f64 * (0.5 + random / 2.0)).round() as u64
}

fn is_rate_limited(status: u16, headers: &HeaderMap) -> bool {
    status == 429
        || (status == 403
            && (headers.contains_key("retry-after")
                || headers
                    .get("x-ratelimit-remaining")
                    .is_some_and(|v| v == "0")))
}

fn retry_after_ms(headers: &HeaderMap) -> Option<u64> {
    let text = headers.get("retry-after")?.to_str().ok()?.trim();
    let seconds = if text.is_empty() {
        0.0
    } else {
        text.parse::<f64>().ok().filter(|s| s.is_finite())?
    };
    Some((seconds * 1000.0).max(0.0) as u64)
}

fn rate_limit_wait_ms(headers: &HeaderMap, now: DateTime<Utc>) -> u64 {
    if let Some(hinted) = retry_after_ms(headers) {
        return hinted;
    }
    limit_header(headers, "reset")
        .and_then(|r| r.trim().parse::<f64>().ok())
        .filter(|r| r.is_finite())
        .map_or(UNKNOWN_RESET_WAIT_MS, |reset| {
            let until = reset * 1000.0 - now.timestamp_millis() as f64;
            until.max(0.0) as u64 + 1000
        })
}

/// What to wait before sending again, `None` when the answer is final: a rate limit (any method) or a 5xx of an idempotent call.
pub(super) fn delay_before(
    status: u16,
    headers: &HeaderMap,
    idempotent: bool,
    attempt: u32,
    seams: &Seams,
) -> Option<Delay> {
    if is_rate_limited(status, headers) {
        return Some(Delay {
            wait_ms: rate_limit_wait_ms(headers, (seams.now)()),
            limited: true,
        });
    }
    if status < 500 || !idempotent {
        return None;
    }
    Some(Delay {
        wait_ms: retry_after_ms(headers).unwrap_or_else(|| backoff_ms(attempt, (seams.random)())),
        limited: false,
    })
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(k, v)| {
                (
                    reqwest::header::HeaderName::from_static(k),
                    HeaderValue::from_str(v).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn backoff_doubles_with_jitter_and_is_capped() {
        let top: Vec<u64> = (0..3).map(|n| backoff_ms(n, 1.0)).collect();
        assert_eq!(top, [500, 1000, 2000]);
        assert_eq!(backoff_ms(0, 0.0), 250);
        assert_eq!(backoff_ms(20, 1.0), 30_000);
        assert_eq!(backoff_ms(500, 1.0), 30_000);
    }

    #[test]
    fn rate_limit_classification() {
        let plain = HeaderMap::new();
        assert!(is_rate_limited(429, &plain));
        assert!(!is_rate_limited(403, &plain));
        assert!(is_rate_limited(403, &headers(&[("retry-after", "3")])));
        assert!(is_rate_limited(
            403,
            &headers(&[("x-ratelimit-remaining", "0")])
        ));
        assert!(!is_rate_limited(
            403,
            &headers(&[("x-ratelimit-remaining", "4")])
        ));
        assert!(!is_rate_limited(500, &plain));
    }

    #[test]
    fn rate_limit_wait_sources() {
        let now = DateTime::from_timestamp(1000, 0).unwrap();
        let wait = |h: &[(&'static str, &str)]| rate_limit_wait_ms(&headers(h), now);
        assert_eq!(wait(&[("retry-after", "3")]), 3000);
        assert_eq!(wait(&[("x-ratelimit-reset", "1010")]), 11_000);
        assert_eq!(wait(&[("ratelimit-reset", "900")]), 1000);
        assert_eq!(
            wait(&[("retry-after", "3"), ("x-ratelimit-reset", "1010")]),
            3000
        );
        assert_eq!(wait(&[("retry-after", "Wed, 21 Oct")]), 60_000);
        assert_eq!(wait(&[]), 60_000);
    }

    #[test]
    fn server_errors_delay_only_idempotent_calls() {
        let seams = Seams {
            random: || 1.0,
            ..Seams::default()
        };
        let none = HeaderMap::new();
        let wait = |status, idem, h: &HeaderMap| {
            delay_before(status, h, idem, 0, &seams).map(|d| (d.wait_ms, d.limited))
        };
        assert_eq!(wait(502, true, &none), Some((500, false)));
        assert_eq!(wait(502, false, &none), None);
        assert_eq!(wait(404, true, &none), None);
        assert_eq!(
            wait(503, true, &headers(&[("retry-after", "7")])),
            Some((7000, false))
        );
        assert_eq!(
            wait(429, false, &headers(&[("retry-after", "3")])),
            Some((3000, true))
        );
    }
}
