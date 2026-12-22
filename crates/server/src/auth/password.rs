use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use constant_time_eq::constant_time_eq;
use sha2::Sha256;

use crate::error::ApiError;

const PBKDF2_PREFIX: &str = "pbkdf2-sha256-v1:";
const PBKDF2_ROUNDS: u32 = 600_000;
const PBKDF2_BYTES: usize = 32;
const LEGACY_ROUNDS: u32 = 25_000;
const LEGACY_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Wrong,
    Right,
    /// Right, and stored as an imported PBKDF2 hash: store it again with `hash`.
    RightButOld,
}

/// The argon2id hash of a new password, as a PHC string.
pub fn hash(password: &str) -> Result<String, ApiError> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| ApiError::Internal(Box::new(error)))
}

/// Checks a password against a stored hash: argon2id, or one of the two PBKDF2 forms the import keeps
/// (`pbkdf2-sha256-v1:` + hex, and the older bare hex), both salted with the stored salt text.
pub fn verify(password: &str, hash: &str, salt: Option<&str>) -> Verdict {
    if hash.starts_with("$argon2") {
        return match Argon2::default().verify_password(password.as_bytes(), hash) {
            Ok(()) => Verdict::Right,
            Err(_) => Verdict::Wrong,
        };
    }
    let Some(salt) = salt else {
        return Verdict::Wrong;
    };
    let (stored, rounds, length) = match hash.strip_prefix(PBKDF2_PREFIX) {
        Some(stored) => (stored, PBKDF2_ROUNDS, PBKDF2_BYTES),
        None => (hash, LEGACY_ROUNDS, LEGACY_BYTES),
    };
    let Some(stored) = unhex(stored).filter(|stored| stored.len() == length) else {
        return Verdict::Wrong;
    };
    let mut derived = vec![0u8; length];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), rounds, &mut derived);
    if constant_time_eq(&derived, &stored) {
        Verdict::RightButOld
    } else {
        Verdict::Wrong
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: &str = "a3f1c2d4e5b6978877665544332211000102030405060708090a0b0c0d0e0f10";
    const CURRENT: &str =
        "pbkdf2-sha256-v1:af20d4a4e3d5ce8edc409408e6052c162a9121f85313a647e4f1f3df6b907eaa";
    const LEGACY: &str = "12062a08ef1eaaf57ad3c996a6713ed4a6cb21efc43ff94f6102e591ead4e2211c50e564eaac6c92768bc5d1ec628e97e0a900a3d6f2eecdc97b1f1776a773b2ab5a1ee0f3c246b6bd6087a532befe37d8621eb7f796c7ddaa7e490a8f1248fd989076bbd86669e0f25d582ba070d5352aad1f15560c5f9abe9e9c9cea46c923cd61483db9d61b978007816036ccabf9dba5851a4657935ffa4808ed0ff2d8a97c3367ecd92d27389222bd45d524866d48abbd1017bd04aba3c2b64c46182939dbb37dca264eb024331837f9c189a4babda25b2245d5ebfbd17c8606f6be9e517b3837097a9ea8aa677e090a6ed4ebc20cc76996137771f4f48aec62aefae270f1ea53517d69113c4751ea6516913a1d56ff64438635a420583a071a6af09eafbd52780ea5ec73d8720b8da28f06618a16e52cd26f12fbcedaba749a907439886684b5b5958162094d2d5448a32f2e5b45680de25c6fa3230b5b699e14fa5be20cf03c9d6c99edf7fdf872cd7af22bf2cbf528ec820513d30c14cca22481d0adb502c80219b38164a94cbe4c85cfa7c0bb20ed937e46d4265498c10e8bfdf1508842c7d56690fce4ee10f7ec9f00d6db56ea6bc941c20fbb7e56ebdb6b83afe24aa8e4318dcb8843cbd3d60a23c593b82f331f7e3d2ed994665560702dc92b64fc08dc7e9ba69ae4fec38563ef1dc74aeec6043ecbcbee08bebcd31027659129";

    #[test]
    fn imported_pbkdf2_hashes_verify_in_both_forms_and_ask_for_a_rehash() {
        let cases = [
            ("pw-123456", CURRENT, Some(SALT), Verdict::RightButOld),
            ("pw-123456", LEGACY, Some(SALT), Verdict::RightButOld),
            ("pw-123457", CURRENT, Some(SALT), Verdict::Wrong),
            ("pw-123457", LEGACY, Some(SALT), Verdict::Wrong),
            ("pw-123456", CURRENT, Some("other-salt"), Verdict::Wrong),
            ("pw-123456", CURRENT, None, Verdict::Wrong),
            (
                "pw-123456",
                "pbkdf2-sha256-v1:zz",
                Some(SALT),
                Verdict::Wrong,
            ),
            ("pw-123456", "", Some(SALT), Verdict::Wrong),
        ];
        for (password, hash, salt, verdict) in cases {
            assert_eq!(verify(password, hash, salt), verdict, "{password} {salt:?}");
        }
    }

    #[test]
    fn a_new_password_is_argon2id_and_verifies_without_a_salt() {
        let stored = hash("pw-123456").unwrap();
        assert!(stored.starts_with("$argon2id$"), "{stored}");
        assert_eq!(verify("pw-123456", &stored, None), Verdict::Right);
        assert_eq!(verify("pw-123457", &stored, None), Verdict::Wrong);
        assert_ne!(hash("pw-123456").unwrap(), stored);
    }
}
