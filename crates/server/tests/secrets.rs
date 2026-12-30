#![allow(clippy::unwrap_used, clippy::expect_used)]

use bauherr_server::config::{Keys, Secret};
use bauherr_server::secrets::{
    SecretError, decrypt, encrypt, file_token, file_token_fits, is_encrypted, picture_token_fits,
    public_file_url, public_picture_url, seal,
};

fn with_keys(encryption: &str, secret: &str) -> Keys {
    Keys {
        secret_key: Secret::new(secret),
        encryption_key: Secret::new(encryption),
    }
}

/// Produced by `encrypt` of the TypeScript server at commit e08a3e51 with `ENCRYPTION_KEY=throwaway-test-key-for-port`.
const FROM_TYPESCRIPT: [(&str, &str); 2] = [
    (
        "enc:v1:rU747uUuqcS466Oh262AOvCADaz8+z9JNWQBslQaDcsAmLwHmGJPls97rWgTaHDbbjWqdNeBkg==",
        "sk-bauherr-0123456789abcdef",
    ),
    (
        "enc:v1:IelT1MOLCQ0ympXkWUhlDTyx2OujkarsQWAvIFKAtPyGt+4Z3mIE9geozTBpdeqK/Zs=",
        "Grüße, 日本語 ✓",
    ),
];

#[test]
fn values_sealed_by_the_typescript_open() {
    let keys = with_keys("throwaway-test-key-for-port", "unused");
    for (stored, plain) in FROM_TYPESCRIPT {
        assert_eq!(decrypt(&keys, stored).unwrap(), plain);
    }
}

#[test]
fn a_sealed_value_has_the_legacy_layout_and_a_fresh_iv_each_time() {
    let keys = with_keys("k", "unused");
    let first = encrypt(&keys, "plain").unwrap();
    let second = encrypt(&keys, "plain").unwrap();
    assert_ne!(first, second);
    assert!(is_encrypted(&first));
    let packed = base64_len(first.strip_prefix("enc:v1:").unwrap());
    assert_eq!(packed, 12 + 16 + "plain".len());
    assert_eq!(decrypt(&keys, &first).unwrap(), "plain");
    assert_eq!(decrypt(&keys, &encrypt(&keys, "").unwrap()).unwrap(), "");
}

fn base64_len(encoded: &str) -> usize {
    let padding = encoded.chars().rev().take_while(|c| *c == '=').count();
    encoded.len() / 4 * 3 - padding
}

#[test]
fn a_value_that_does_not_open_is_an_error_not_garbage() {
    let sealed = encrypt(&with_keys("one", "unused"), "plain").unwrap();
    let other_key = with_keys("two", "unused");
    let swap = |to: char, other: char| {
        let last = if sealed.ends_with(to) { other } else { to };
        format!("{}{last}", &sealed[..sealed.len() - 1])
    };
    let flipped = swap('A', 'C');
    let tampered = swap('B', 'D');
    assert_eq!(
        decrypt(&with_keys("one", "unused"), &tampered),
        Err(SecretError::Undecryptable)
    );
    for stored in [
        sealed.as_str(),
        flipped.as_str(),
        "enc:v1:",
        "enc:v1:short",
        "enc:v1:@@@@",
        "x",
        "ü",
    ] {
        assert_eq!(
            decrypt(&other_key, stored),
            Err(SecretError::Undecryptable),
            "{stored}"
        );
    }
}

#[test]
fn seal_encrypts_once_and_leaves_empty_values_alone() {
    let keys = with_keys("k", "unused");
    let sealed = seal(&keys, "secret").unwrap();
    assert!(is_encrypted(&sealed));
    assert_eq!(seal(&keys, &sealed).unwrap(), sealed);
    assert_eq!(seal(&keys, "").unwrap(), "");
    assert_eq!(decrypt(&keys, &sealed).unwrap(), "secret");
}

#[test]
fn request_links_keep_the_signature_of_links_already_posted() {
    let keys = with_keys("unused", "throwaway-secret");
    assert_eq!(
        file_token(&keys, 12, 34),
        "SHKNBJSJ3wd89UnauHOwhCxYpC-XG0llHaEXzMLxkgg"
    );
    assert_eq!(
        public_file_url("https://b.example", &keys, 12, 34),
        "https://b.example/api/request-files/12/34/SHKNBJSJ3wd89UnauHOwhCxYpC-XG0llHaEXzMLxkgg"
    );
    assert_eq!(
        public_picture_url("https://b.example", &keys, 5, 6),
        "https://b.example/api/request-pictures/5/6/WAd2fQmVQCLGNrbZjqMiuaqyKcp5vJntcVDYnBov1T8"
    );
}

#[test]
fn a_link_token_fits_only_its_own_ids_and_key() {
    let keys = with_keys("unused", "throwaway-secret");
    let token = file_token(&keys, 12, 34);
    assert!(file_token_fits(&keys, 12, 34, &token));
    assert!(!file_token_fits(&keys, 12, 35, &token));
    assert!(!file_token_fits(&keys, 13, 34, &token));
    assert!(!file_token_fits(&keys, 12, 34, ""));
    assert!(!file_token_fits(&keys, 12, 34, &token[1..]));
    assert!(!picture_token_fits(&keys, 12, 34, &token));
    assert!(!file_token_fits(
        &with_keys("unused", "another"),
        12,
        34,
        &token
    ));
    let picture = "WAd2fQmVQCLGNrbZjqMiuaqyKcp5vJntcVDYnBov1T8";
    assert!(picture_token_fits(&keys, 5, 6, picture));
}

#[test]
fn secret_keys_at_and_beyond_the_hmac_block_size_sign_like_the_typescript() {
    let long = with_keys("unused", &"k".repeat(100));
    let token = file_token(&long, 1, 2);
    assert_eq!(token, "4O9QUT66SNK9upJObPcOFAgditydrRta1RmwdKRZ6CE");
    assert!(file_token_fits(&long, 1, 2, &token));
}
