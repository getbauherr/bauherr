use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use axum::http::HeaderMap;
use chrono::{DateTime, TimeDelta, Utc};

pub const IP_WINDOW_MS: i64 = 60_000;
pub const UNVERIFIED_IP: &str = "ip:unverified";
const WARN_EVERY_MS: i64 = 10 * 60_000;
const SWEEP_ABOVE: usize = 10_000;

/// Failed sign-ins per address of this process.
pub static LOGIN_FAILURES: LazyLock<IpLimiter> = LazyLock::new(IpLimiter::default);

static PROXY_WARNING: Throttle = Throttle::new(WARN_EVERY_MS);

/// The address a sign-in is counted under: the `x-forwarded-for` entry `hops` from the right. `None` when
/// `hops` is 0 (the limit is off); `UNVERIFIED_IP` when the header has fewer entries than `hops`.
pub fn client_ip(headers: &HeaderMap, hops: u32, now: DateTime<Utc>) -> Option<String> {
    let hops = usize::try_from(hops).unwrap_or(usize::MAX);
    if hops == 0 {
        return None;
    }
    let parts: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|line| line.to_str().ok())
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() >= hops {
        return Some(parts[parts.len() - hops].to_owned());
    }
    if PROXY_WARNING.due(now) {
        tracing::warn!(
            "login IP key: request had {} x-forwarded-for entries, TRUSTED_PROXY_HOPS={hops}; check the proxy chain",
            parts.len()
        );
    }
    Some(UNVERIFIED_IP.to_owned())
}

struct Window {
    failures: u32,
    reset: DateTime<Utc>,
}

/// Counts failed sign-ins per address in a window of `IP_WINDOW_MS` that starts with the first failure.
#[derive(Default)]
pub struct IpLimiter(Mutex<HashMap<String, Window>>);

impl IpLimiter {
    pub fn blocked(&self, ip: &str, now: DateTime<Utc>, max_failures: u32) -> bool {
        let windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        windows
            .get(ip)
            .is_some_and(|window| window.reset > now && window.failures >= max_failures)
    }

    pub fn failed(&self, ip: &str, now: DateTime<Utc>) {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if windows.len() > SWEEP_ABOVE {
            windows.retain(|_, window| window.reset > now);
        }
        match windows.get_mut(ip) {
            Some(window) if window.reset > now => window.failures += 1,
            _ => {
                let window = Window {
                    failures: 1,
                    reset: now + TimeDelta::milliseconds(IP_WINDOW_MS),
                };
                windows.insert(ip.to_owned(), window);
            }
        }
    }
}

struct Throttle {
    every_ms: i64,
    last: Mutex<Option<DateTime<Utc>>>,
}

impl Throttle {
    const fn new(every_ms: i64) -> Self {
        Self {
            every_ms,
            last: Mutex::new(None),
        }
    }

    fn due(&self, now: DateTime<Utc>) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|at| (now - at).num_milliseconds() >= self.every_ms);
        if due {
            *last = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + seconds, 0).unwrap()
    }

    fn xff(lines: &[&'static str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for line in lines {
            headers.append("x-forwarded-for", HeaderValue::from_static(line));
        }
        headers
    }

    #[test]
    fn the_address_is_the_entry_the_trusted_hops_from_the_right() {
        let cases: [(&[&str], u32, Option<&str>); 10] = [
            (&["6.6.6.6, 203.0.113.7"], 1, Some("203.0.113.7")),
            (&["203.0.113.7"], 1, Some("203.0.113.7")),
            (&["6.6.6.6, 203.0.113.7, 10.0.0.2"], 2, Some("203.0.113.7")),
            (&["203.0.113.7, 10.0.0.2"], 2, Some("203.0.113.7")),
            (
                &["6.6.6.6", "203.0.113.7 , 10.0.0.2"],
                2,
                Some("203.0.113.7"),
            ),
            (&["6.6.6.6, 203.0.113.7"], 0, None),
            (&[], 0, None),
            (&["10.0.0.2"], 2, Some(UNVERIFIED_IP)),
            (&["6.6.6.6"], 2, Some(UNVERIFIED_IP)),
            (&[], 1, Some(UNVERIFIED_IP)),
        ];
        for (lines, hops, ip) in cases {
            assert_eq!(
                client_ip(&xff(lines), hops, at(0)).as_deref(),
                ip,
                "{lines:?} with {hops} hops"
            );
        }
    }

    #[test]
    fn the_proxy_chain_warning_comes_at_most_every_ten_minutes() {
        let warning = Throttle::new(WARN_EVERY_MS);
        let answers = [0, 1, 599, 600, 601, 1200].map(|second| warning.due(at(second)));
        assert_eq!(answers, [true, false, false, true, false, true]);
    }

    #[test]
    fn an_address_is_blocked_from_the_limit_until_its_window_ends() {
        let limiter = IpLimiter::default();
        for second in 0..9 {
            limiter.failed("203.0.113.7", at(second));
            assert!(!limiter.blocked("203.0.113.7", at(second), 10));
        }
        limiter.failed("203.0.113.7", at(30));
        assert!(limiter.blocked("203.0.113.7", at(30), 10));
        assert!(limiter.blocked("203.0.113.7", at(59), 10));
        assert!(!limiter.blocked("203.0.113.8", at(30), 10));
        assert!(!limiter.blocked("203.0.113.7", at(60), 10));

        limiter.failed("203.0.113.7", at(60));
        assert!(!limiter.blocked("203.0.113.7", at(61), 1 + 1));
        assert!(limiter.blocked("203.0.113.7", at(61), 1));
    }
}
