use aes_gcm::aead::{Aead, Nonce};
use aes_gcm::{Aes256Gcm, Key, KeyInit};
use base64::Engine;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{
    GeneralPurpose, GeneralPurposeConfig, STANDARD, URL_SAFE_NO_PAD,
};
use constant_time_eq::constant_time_eq;
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::config::Keys;

const PREFIX: &str = "enc:v1:";
const IV_LEN: usize = 12;
const TAG_LEN: usize = 16;
const BLOCK: usize = 64;

static LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// The stored value is not valid base64, too short, or was sealed with another key.
    #[error("the stored secret cannot be decrypted")]
    Undecryptable,
    #[error("the system has no random source")]
    NoRandom,
}

fn cipher(keys: &Keys) -> Aes256Gcm {
    let key: [u8; 32] = Sha256::digest(keys.encryption_key.expose().as_bytes()).into();
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(key))
}

#[must_use]
pub fn is_encrypted(value: &str) -> bool {
    value.starts_with(PREFIX)
}

/// `enc:v1:` + base64(iv(12) | tag(16) | ciphertext), key = SHA-256 of `ENCRYPTION_KEY`.
pub fn encrypt(keys: &Keys, plain: &str) -> Result<String, SecretError> {
    let mut iv = [0_u8; IV_LEN];
    getrandom::fill(&mut iv).map_err(|_| SecretError::NoRandom)?;
    let sealed = cipher(keys)
        .encrypt(&Nonce::<Aes256Gcm>::from(iv), plain.as_bytes())
        .map_err(|_| SecretError::Undecryptable)?;
    let (body, tag) = sealed.split_at(sealed.len() - TAG_LEN);
    let mut packed = Vec::with_capacity(IV_LEN + sealed.len());
    packed.extend_from_slice(&iv);
    packed.extend_from_slice(tag);
    packed.extend_from_slice(body);
    Ok(format!("{PREFIX}{}", STANDARD.encode(packed)))
}

/// The inverse of [`encrypt`]. The prefix is stripped by length, as the TypeScript did, not checked.
pub fn decrypt(keys: &Keys, stored: &str) -> Result<String, SecretError> {
    let packed = stored
        .get(PREFIX.len()..)
        .and_then(|rest| LENIENT.decode(rest).ok())
        .filter(|bytes| bytes.len() >= IV_LEN + TAG_LEN)
        .ok_or(SecretError::Undecryptable)?;
    let (iv, rest) = packed.split_at(IV_LEN);
    let (tag, body) = rest.split_at(TAG_LEN);
    let sealed = [body, tag].concat();
    let plain = cipher(keys)
        .decrypt(
            &Nonce::<Aes256Gcm>::try_from(iv).map_err(|_| SecretError::Undecryptable)?,
            sealed.as_slice(),
        )
        .map_err(|_| SecretError::Undecryptable)?;
    String::from_utf8(plain).map_err(|_| SecretError::Undecryptable)
}

/// Encrypts a non-empty value that is not encrypted yet; anything else stays as it is.
pub fn seal(keys: &Keys, value: &str) -> Result<String, SecretError> {
    if value.is_empty() || is_encrypted(value) {
        Ok(value.to_owned())
    } else {
        encrypt(keys, value)
    }
}

fn sign(keys: &Keys, input: &str) -> String {
    let raw = keys.secret_key.expose().as_bytes();
    let mut block = [0_u8; BLOCK];
    if raw.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(raw));
    } else {
        block[..raw.len()].copy_from_slice(raw);
    }
    let mut mac = <Hmac<Sha256> as HmacKeyInit>::new(&block.into());
    mac.update(input.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

fn fits(want: &str, got: &str) -> bool {
    constant_time_eq(want.as_bytes(), got.as_bytes())
}

/// Signature of a request file link: HMAC-SHA256 over `request-file:<conversation>:<file>`, base64url.
#[must_use]
pub fn file_token(keys: &Keys, conversation_id: i64, file_id: i64) -> String {
    sign(keys, &format!("request-file:{conversation_id}:{file_id}"))
}

#[must_use]
pub fn file_token_fits(keys: &Keys, conversation_id: i64, file_id: i64, token: &str) -> bool {
    fits(&file_token(keys, conversation_id, file_id), token)
}

#[must_use]
pub fn public_file_url(origin: &str, keys: &Keys, conversation_id: i64, file_id: i64) -> String {
    let token = file_token(keys, conversation_id, file_id);
    format!("{origin}/api/request-files/{conversation_id}/{file_id}/{token}")
}

/// Signature of a request picture link: HMAC-SHA256 over `request-picture:<record>:<attachment>`, base64url.
#[must_use]
pub fn picture_token(keys: &Keys, record_id: i64, attachment_id: i64) -> String {
    sign(
        keys,
        &format!("request-picture:{record_id}:{attachment_id}"),
    )
}

#[must_use]
pub fn picture_token_fits(keys: &Keys, record_id: i64, attachment_id: i64, token: &str) -> bool {
    fits(&picture_token(keys, record_id, attachment_id), token)
}

#[must_use]
pub fn public_picture_url(origin: &str, keys: &Keys, record_id: i64, attachment_id: i64) -> String {
    let token = picture_token(keys, record_id, attachment_id);
    format!("{origin}/api/request-pictures/{record_id}/{attachment_id}/{token}")
}
