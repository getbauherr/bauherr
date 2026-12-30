pub mod account;
pub mod claims;
mod flow;

use std::sync::Once;

use reqwest::Url;

use crate::config::{Config, OidcConfig};

pub use flow::{Failure, Transaction, begin, finish};

pub const OIDC_COOKIE: &str = "bauherr-oidc";
pub const OIDC_COOKIE_PATH: &str = "/auth/oidc";
pub const OIDC_COOKIE_MAX_AGE_S: i64 = 600;

static WARNED: Once = Once::new();

#[cfg(feature = "fake-forge")]
fn insecure_issuer(oidc: &OidcConfig) -> bool {
    oidc.insecure
}

#[cfg(not(feature = "fake-forge"))]
fn insecure_issuer(_oidc: &OidcConfig) -> bool {
    false
}

fn issuer_ok(oidc: &OidcConfig) -> bool {
    let Some(url) = oidc
        .issuer
        .as_deref()
        .and_then(|issuer| Url::parse(issuer).ok())
    else {
        return false;
    };
    url.scheme() == "https" || (url.scheme() == "http" && insecure_issuer(oidc))
}

/// The first setting OIDC sign-in lacks; `None` when it is switched on.
pub fn missing(config: &Config) -> Option<&'static str> {
    let oidc = &config.oidc;
    if !issuer_ok(oidc) {
        Some("OIDC_ISSUER")
    } else if oidc.client_id.is_none() {
        Some("OIDC_CLIENT_ID")
    } else if !matches!(oidc.client_secret(), Ok(Some(_))) {
        Some("OIDC_CLIENT_SECRET")
    } else if !config.public_url_is_set() {
        Some("PUBLIC_URL")
    } else {
        None
    }
}

pub fn enabled(config: &Config) -> bool {
    missing(config).is_none()
}

/// Says once per process which setting keeps OIDC off, when an issuer is set at all.
pub fn warn_if_misconfigured(config: &Config) {
    if let (Some(missing), Some(_)) = (missing(config), &config.oidc.issuer) {
        WARNED.call_once(|| tracing::warn!("OIDC disabled: {missing} is missing or invalid"));
    }
}

/// The name on the sign-in button: `OIDC_DISPLAY_NAME`, else the host of the issuer.
pub fn display_name(oidc: &OidcConfig) -> String {
    if let Some(name) = &oidc.display_name {
        return name.clone();
    }
    let issuer = oidc
        .issuer
        .as_deref()
        .and_then(|issuer| Url::parse(issuer).ok());
    match issuer {
        Some(url) => match (url.host_str(), url.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_owned(),
            (None, _) => String::new(),
        },
        None => String::new(),
    }
}

pub fn redirect_uri(config: &Config) -> String {
    format!("{}/auth/oidc/callback", config.public_url())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn config(flags: &[&str]) -> Config {
        let required = ["bauherr", "--database-url", "postgres://unused"];
        Config::try_parse_from(required.iter().chain(flags))
            .unwrap()
            .normalized()
    }

    const ISSUER: [&str; 2] = ["--oidc-issuer", "https://idp.test/realms/x"];
    const CLIENT: [&str; 2] = ["--oidc-client-id", "bauherr"];
    const SECRET: [&str; 2] = ["--oidc-client-secret", "s"];
    const PUBLIC: [&str; 2] = ["--public-url", "https://bauherr.test"];

    #[test]
    fn oidc_names_the_first_missing_setting() {
        let cases: [(Vec<&str>, Option<&str>); 7] = [
            (vec![], Some("OIDC_ISSUER")),
            (
                [CLIENT, SECRET, ["--oidc-issuer", "not a url"]].concat(),
                Some("OIDC_ISSUER"),
            ),
            (
                [CLIENT, SECRET, ["--oidc-issuer", "http://localhost:4010"]].concat(),
                Some("OIDC_ISSUER"),
            ),
            ([ISSUER, SECRET].concat(), Some("OIDC_CLIENT_ID")),
            ([ISSUER, CLIENT].concat(), Some("OIDC_CLIENT_SECRET")),
            ([ISSUER, CLIENT, SECRET].concat(), Some("PUBLIC_URL")),
            ([ISSUER, CLIENT, SECRET, PUBLIC].concat(), None),
        ];
        for (flags, setting) in cases {
            assert_eq!(missing(&config(&flags)), setting, "{flags:?}");
        }
    }

    #[cfg(feature = "fake-forge")]
    #[test]
    fn an_http_issuer_is_accepted_only_with_the_test_flag() {
        let flags = [CLIENT, SECRET, ["--oidc-issuer", "http://localhost:4010"]].concat();
        assert_eq!(missing(&config(&flags)), Some("OIDC_ISSUER"));
        let insecure = [flags, PUBLIC.to_vec(), vec!["--e2e-oidc-insecure"]].concat();
        assert_eq!(missing(&config(&insecure)), None);
    }

    #[test]
    fn the_button_names_the_provider_by_its_display_name_or_host() {
        let cases: [(Vec<&str>, &str); 4] = [
            (ISSUER.to_vec(), "idp.test"),
            (
                vec!["--oidc-issuer", "http://localhost:4010/x"],
                "localhost:4010",
            ),
            (
                [ISSUER, ["--oidc-display-name", "Acme SSO"]].concat(),
                "Acme SSO",
            ),
            (vec![], ""),
        ];
        for (flags, name) in cases {
            assert_eq!(display_name(&config(&flags).oidc), name, "{flags:?}");
        }
    }
}
