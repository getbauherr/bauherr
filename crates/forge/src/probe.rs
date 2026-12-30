//! Release probe: does a public https address answer with the commit at one of the usual version paths.

use std::time::Duration;

use reqwest::Url;
use reqwest::redirect::Policy;

const PATHS: [&str; 5] = ["", "/api/health", "/health", "/api/version", "/version"];
const TIMEOUT: Duration = Duration::from_secs(5);
const SHORT: usize = 7;

fn is_private_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let ipv4 = {
        let parts: Vec<&str> = host.split('.').collect();
        parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    host == "localhost"
        || host
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld == "local" || tld == "internal")
        || (host.starts_with('[') && host.ends_with(']'))
        || ipv4
        || !host.contains('.')
}

fn may_probe(base: &Url) -> bool {
    base.scheme() == "https" && !is_private_host(base.host_str().unwrap_or(""))
}

async fn answers_with(base: &Url, sha: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(TIMEOUT)
        .build()
    else {
        return false;
    };
    let short: String = sha.chars().take(SHORT).collect();
    for path in PATHS {
        let Ok(url) = base.join(path) else {
            continue;
        };
        let Ok(response) = client.get(url).send().await else {
            continue;
        };
        if response.status().is_success()
            && response
                .text()
                .await
                .is_ok_and(|body| body.contains(&short))
        {
            return true;
        }
    }
    false
}

/// True when the public https address `url` answers with the first seven characters of `sha`.
/// Refuses other schemes, `localhost`, `*.local`, `*.internal`, IP literals and hosts without a dot; never follows a redirect.
pub async fn commit(url: &str, sha: &str) -> bool {
    match Url::parse(url) {
        Ok(base) if may_probe(&base) => answers_with(&base, sha).await,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[test]
    fn only_public_https_hosts_are_probed() {
        let cases = [
            ("https://app.example.com", true),
            ("https://example.com/base", true),
            ("http://app.example.com", false),
            ("https://localhost", false),
            ("https://LOCALHOST:8443", false),
            ("https://10.0.0.1", false),
            ("https://127.1", false),
            ("https://[::1]", false),
            ("https://intranet", false),
            ("https://box.local", false),
            ("https://svc.internal", false),
            ("not a url", false),
        ];
        for (url, want) in cases {
            let allowed = Url::parse(url).is_ok_and(|u| may_probe(&u));
            assert_eq!(allowed, want, "{url}");
        }
    }

    #[tokio::test]
    async fn finds_the_short_sha_at_a_version_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/version"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{\"commit\":\"abcdef1\"}"))
            .mount(&server)
            .await;
        let base = Url::parse(&server.uri()).unwrap();
        assert!(answers_with(&base, "abcdef1234567").await);
        assert!(!answers_with(&base, "9999999aaaa").await);
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(302).insert_header("location", "/elsewhere"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/elsewhere"))
            .respond_with(ResponseTemplate::new(200).set_body_string("abcdef1"))
            .mount(&server)
            .await;
        let base = Url::parse(&server.uri()).unwrap();
        assert!(!answers_with(&base, "abcdef1").await);
    }
}
