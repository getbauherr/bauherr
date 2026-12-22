//! Whether a webhook delivery carries the secret of its Connection.

use std::fmt::Write;

use constant_time_eq::constant_time_eq;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

/// GitHub signs the raw body: `X-Hub-Signature-256: sha256=<hex of HMAC-SHA256>`.
pub fn verify_github(secret: &str, raw: &[u8], signature: Option<&str>) -> bool {
    let (Some(signature), Ok(mut mac)) =
        (signature, Hmac::<Sha256>::new_from_slice(secret.as_bytes()))
    else {
        return false;
    };
    mac.update(raw);
    let mut expected = String::from("sha256=");
    for byte in mac.finalize().into_bytes() {
        let _ = write!(expected, "{byte:02x}");
    }
    constant_time_eq(signature.as_bytes(), expected.as_bytes())
}

/// GitLab sends the secret itself as `X-Gitlab-Token`.
pub fn verify_gitlab(secret: &str, token: Option<&str>) -> bool {
    token.is_some_and(|token| constant_time_eq(&Sha256::digest(token), &Sha256::digest(secret)))
}
