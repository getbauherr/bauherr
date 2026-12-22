pub mod access;
pub mod accounts;
pub mod cookies;
mod email;
pub mod keys;
pub mod limiter;
pub mod login;
pub mod oidc;
pub mod password;
pub mod people;
pub mod sessions;

use std::fmt::Write;

use sha2::{Digest, Sha256};

use crate::error::ApiError;

/// How a token is stored: the sha256 of its text, in hex.
pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// 32 random bytes in hex.
pub(crate) fn random_token() -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| ApiError::Internal(Box::new(error)))?;
    Ok(hex(&bytes))
}
