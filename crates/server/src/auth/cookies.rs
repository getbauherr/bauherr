use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};

use crate::config::Config;
use crate::error::ApiError;

/// The value of the request cookie `name`.
pub fn read<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|line| line.to_str().ok())
        .flat_map(|line| line.split(';'))
        .find_map(|pair| pair.trim_start().strip_prefix(name)?.strip_prefix('='))
}

pub struct SetCookie<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub path: &'a str,
    /// Seconds; 0 deletes the cookie.
    pub max_age: i64,
    pub http_only: bool,
}

/// A `Set-Cookie` value: `SameSite=Lax`, and `Secure` when `PUBLIC_URL` is https.
pub fn set(config: &Config, cookie: &SetCookie<'_>) -> Result<HeaderValue, ApiError> {
    let mut text = format!(
        "{}={}; Path={}; Max-Age={}; SameSite=Lax",
        cookie.name, cookie.value, cookie.path, cookie.max_age
    );
    if cookie.http_only {
        text.push_str("; HttpOnly");
    }
    if config.public_url().starts_with("https:") {
        text.push_str("; Secure");
    }
    HeaderValue::try_from(text).map_err(|error| ApiError::Internal(Box::new(error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cookie_is_read_by_its_exact_name() {
        let mut headers = HeaderMap::new();
        headers.append(COOKIE, HeaderValue::from_static("a=1;  bauherr-ws=acme"));
        headers.append(COOKIE, HeaderValue::from_static("bauherr-session=abc; x"));
        let cases = [
            ("bauherr-session", Some("abc")),
            ("bauherr-ws", Some("acme")),
            ("a", Some("1")),
            ("bauherr", None),
            ("x", None),
        ];
        for (name, value) in cases {
            assert_eq!(read(&headers, name), value, "{name}");
        }
    }
}
