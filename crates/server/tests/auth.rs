#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::body::Body;
use axum::http::header::{CONTENT_TYPE, ORIGIN, SET_COOKIE};
use axum::http::{Request, StatusCode};
use bauherr_server::auth::login::{ACCOUNT_LOCKED, WRONG_CREDENTIALS};
use bauherr_server::auth::{password, sha256_hex};
use chrono::{DateTime, TimeDelta, Utc};
use common::{ORIGIN_URL, Reply, TestApp, account};
use serde_json::json;
use sqlx::PgPool;

const PASSWORD: &str = "pw-123456";
const SALT: &str = "a3f1c2d4e5b6978877665544332211000102030405060708090a0b0c0d0e0f10";
const PBKDF2: &str =
    "pbkdf2-sha256-v1:af20d4a4e3d5ce8edc409408e6052c162a9121f85313a647e4f1f3df6b907eaa";

async fn with_password(pool: &PgPool, email: &str, hash: &str, salt: Option<&str>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO accounts (email, role, password_hash, password_salt) VALUES ($1, 'bauherr', $2, $3)
         RETURNING id",
    )
    .bind(email)
    .bind(hash)
    .bind(salt)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn sign_in(app: &TestApp, address: Option<&str>, email: &str, password: &str) -> Reply {
    let mut request = Request::post("/api/auth/login")
        .header(ORIGIN, ORIGIN_URL)
        .header(CONTENT_TYPE, "application/json");
    if let Some(address) = address {
        request = request.header("x-forwarded-for", address);
    }
    let body = json!({ "email": email, "password": password }).to_string();
    app.send(request.body(Body::from(body)).unwrap()).await
}

fn answer(reply: &Reply) -> (u16, String) {
    (reply.status.as_u16(), reply.text())
}

fn refusal(status: u16, sentence: &str) -> (u16, String) {
    (status, json!({ "error": sentence }).to_string())
}

fn cookie_of(reply: &Reply) -> String {
    let set = reply.headers[SET_COOKIE].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

async fn signed_in(app: &TestApp, cookie: &str) -> bool {
    app.get_as(cookie, "/api/auth/config").await.json()["signedIn"] == true
}

async fn attempts(pool: &PgPool, id: i64) -> (i32, Option<DateTime<Utc>>) {
    sqlx::query_as("SELECT login_attempts, lock_until FROM accounts WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn sign_in_answers_by_the_credentials(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    with_password(&pool, "ada@example.com", PBKDF2, Some(SALT)).await;
    account(&pool, "sso@example.com", "bauherr").await;
    let wrong = refusal(401, WRONG_CREDENTIALS);
    let missing = refusal(400, "Send the email and the password.");
    let cases = [
        ("ada@example.com", PASSWORD, (204, String::new())),
        ("  Ada@Example.COM ", PASSWORD, (204, String::new())),
        ("ada@example.com", "pw-1234567", wrong.clone()),
        ("nobody@example.com", PASSWORD, wrong.clone()),
        ("sso@example.com", PASSWORD, wrong),
        ("", PASSWORD, missing.clone()),
        ("ada@example.com", "  ", missing),
    ];
    for (email, password, expected) in cases {
        let reply = sign_in(&app, Some("203.0.113.1"), email, password).await;
        assert_eq!(answer(&reply), expected, "{email} {password}");
        assert_eq!(
            reply.headers.contains_key(SET_COOKIE),
            reply.status == StatusCode::NO_CONTENT
        );
    }
}

#[sqlx::test]
async fn the_session_cookie_carries_a_token_that_is_stored_only_as_its_hash(pool: PgPool) {
    with_password(&pool, "ada@example.com", PBKDF2, Some(SALT)).await;
    let cases = [
        (
            ORIGIN_URL,
            "; Path=/; Max-Age=1209600; SameSite=Lax; HttpOnly",
        ),
        (
            "https://bauherr.example.com",
            "; Path=/; Max-Age=1209600; SameSite=Lax; HttpOnly; Secure",
        ),
    ];
    for (public_url, attributes) in cases {
        let app = TestApp::with_flags(pool.clone(), &["--public-url", public_url]);
        let request = Request::post("/api/auth/login")
            .header(ORIGIN, public_url)
            .header(CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", "203.0.113.2")
            .body(Body::from(
                json!({ "email": "ada@example.com", "password": PASSWORD }).to_string(),
            ))
            .unwrap();
        let reply = app.send(request).await;

        let set = reply.headers[SET_COOKIE].to_str().unwrap();
        let token = set
            .strip_prefix("bauherr-session=")
            .and_then(|rest| rest.strip_suffix(attributes))
            .unwrap_or_else(|| panic!("{set}"));
        assert_eq!(token.len(), 64);
        let stored: Vec<String> = sqlx::query_scalar("SELECT token_hash FROM sessions")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(stored.contains(&sha256_hex(token)));
        assert!(!stored.iter().any(|hash| hash == token));
        assert!(signed_in(&app, &cookie_of(&reply)).await);
    }
}

#[sqlx::test]
async fn the_fifth_wrong_password_locks_the_account_for_ten_minutes(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let id = with_password(&pool, "ada@example.com", PBKDF2, Some(SALT)).await;
    let address = Some("203.0.113.3");
    let wrong = refusal(401, WRONG_CREDENTIALS);
    let locked = refusal(401, ACCOUNT_LOCKED);
    let start = app.state.clock.now();

    for attempt in 1..=5 {
        let reply = sign_in(&app, address, "ada@example.com", "wrong").await;
        assert_eq!(answer(&reply), wrong, "attempt {attempt}");
    }
    let until = start + TimeDelta::minutes(10);
    assert_eq!(attempts(&pool, id).await, (5, Some(until)));

    for password in [PASSWORD, "wrong"] {
        let reply = sign_in(&app, address, "ada@example.com", password).await;
        assert_eq!(answer(&reply), locked, "{password}");
    }
    assert_eq!(attempts(&pool, id).await, (5, Some(until)));

    app.clock
        .advance(TimeDelta::minutes(10) - TimeDelta::milliseconds(1));
    let reply = sign_in(&app, address, "ada@example.com", PASSWORD).await;
    assert_eq!(answer(&reply), locked);

    app.clock.advance(TimeDelta::milliseconds(1));
    let reply = sign_in(&app, address, "ada@example.com", "wrong").await;
    assert_eq!(answer(&reply), wrong);
    assert_eq!(attempts(&pool, id).await, (1, None));

    let reply = sign_in(&app, address, "ada@example.com", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(attempts(&pool, id).await, (0, None));
}

#[sqlx::test]
async fn an_imported_password_is_stored_as_argon2id_after_its_first_sign_in(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let modern = password::hash(PASSWORD).unwrap();
    let cases = [
        ("old@example.com", PBKDF2, Some(SALT), true),
        ("new@example.com", modern.as_str(), None, false),
    ];
    for (email, hash, salt, rehashed) in cases {
        let id = with_password(&pool, email, hash, salt).await;
        for round in 1..=2 {
            let reply = sign_in(&app, Some("203.0.113.4"), email, PASSWORD).await;
            assert_eq!(
                reply.status,
                StatusCode::NO_CONTENT,
                "{email} round {round}"
            );
        }
        let (stored, salt): (String, Option<String>) =
            sqlx::query_as("SELECT password_hash, password_salt FROM accounts WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(stored.starts_with("$argon2id$"), "{email}");
        assert_eq!(stored != hash, rehashed, "{email}");
        assert_eq!(salt, None, "{email}");
    }
}

#[sqlx::test]
async fn an_address_is_refused_after_its_failed_sign_ins_until_the_window_ends(pool: PgPool) {
    let flags = ["--login-ip-max-attempts", "3", "--trusted-proxy-hops", "2"];
    let app = TestApp::with_flags(pool.clone(), &flags);
    with_password(&pool, "ada@example.com", PBKDF2, Some(SALT)).await;
    let busy = refusal(429, WRONG_CREDENTIALS);
    let office = "198.51.100.1, 198.51.100.7, 10.0.0.1";

    for _ in 0..5 {
        let reply = sign_in(&app, Some(office), "ada@example.com", PASSWORD).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    for spoofed in ["1.1.1.1", "2.2.2.2", "3.3.3.3"] {
        let chain = format!("{spoofed}, 198.51.100.8, 10.0.0.1");
        let reply = sign_in(&app, Some(&chain), "nobody@example.com", "x").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{spoofed}");
    }
    let blocked = "4.4.4.4, 198.51.100.8, 10.0.0.1";
    let reply = sign_in(&app, Some(blocked), "ada@example.com", PASSWORD).await;
    assert_eq!(answer(&reply), busy);
    let reply = sign_in(&app, Some(office), "ada@example.com", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    app.clock.advance(TimeDelta::seconds(60));
    let reply = sign_in(&app, Some(blocked), "ada@example.com", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
}

#[sqlx::test]
async fn sign_ins_without_a_trusted_address_share_one_limit_and_no_hops_switch_it_off(
    pool: PgPool,
) {
    let limited = TestApp::with_flags(pool.clone(), &["--login-ip-max-attempts", "2"]);
    for _ in 0..2 {
        let reply = sign_in(&limited, None, "nobody@example.com", "x").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    let reply = sign_in(&limited, None, "nobody@example.com", "x").await;
    assert_eq!(answer(&reply), refusal(429, WRONG_CREDENTIALS));
    let reply = sign_in(&limited, Some("203.0.113.6"), "nobody@example.com", "x").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    let flags = ["--login-ip-max-attempts", "2", "--trusted-proxy-hops", "0"];
    let open = TestApp::with_flags(pool, &flags);
    for _ in 0..4 {
        let reply = sign_in(&open, Some("203.0.113.7"), "nobody@example.com", "x").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test]
async fn a_session_lasts_fourteen_days(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, cookie) = app.signed_in("ada@example.com", "bauherr").await;

    app.clock
        .advance(TimeDelta::days(14) - TimeDelta::milliseconds(1));
    assert!(signed_in(&app, &cookie).await);
    app.clock.advance(TimeDelta::milliseconds(1));
    assert!(!signed_in(&app, &cookie).await);
    let reply = app.post_as(&cookie, "/api/auth/logout", &json!({})).await;
    assert_eq!(answer(&reply), refusal(401, "Sign in first."));
}

#[sqlx::test]
async fn signing_out_ends_every_session_of_the_account(pool: PgPool) {
    let app = TestApp::new(pool);
    let (ada, laptop) = app.signed_in("ada@example.com", "product-owner").await;
    let phone = app.session(ada).await;
    let (_, other) = app.signed_in("bob@example.com", "bauherr").await;

    let reply = app.post_as(&laptop, "/api/auth/logout", &json!({})).await;

    assert_eq!(answer(&reply), (204, String::new()));
    assert_eq!(
        reply.headers[SET_COOKIE],
        "bauherr-session=; Path=/; Max-Age=0; SameSite=Lax; HttpOnly"
    );
    for (cookie, still) in [(&laptop, false), (&phone, false), (&other, true)] {
        assert_eq!(signed_in(&app, cookie).await, still);
    }
}

#[sqlx::test]
async fn a_locked_account_has_no_session_until_the_lock_ends(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (ada, cookie) = app.signed_in("ada@example.com", "bauherr").await;
    sqlx::query("UPDATE accounts SET lock_until = $2 WHERE id = $1")
        .bind(ada)
        .bind(app.state.clock.now() + TimeDelta::minutes(10))
        .execute(&pool)
        .await
        .unwrap();

    assert!(!signed_in(&app, &cookie).await);
    app.clock.advance(TimeDelta::minutes(10));
    assert!(signed_in(&app, &cookie).await);
}

#[sqlx::test]
async fn the_sign_in_page_learns_whether_oidc_is_on(pool: PgPool) {
    let oidc = [
        "--oidc-issuer",
        "https://idp.example.com/realms/acme",
        "--oidc-client-id",
        "bauherr",
        "--oidc-client-secret",
        "s",
    ];
    let cases = [
        (
            &[][..],
            json!({ "signedIn": false, "oidc": false, "oidcName": null }),
        ),
        (
            &oidc[..],
            json!({ "signedIn": false, "oidc": true, "oidcName": "idp.example.com" }),
        ),
        (
            &oidc[..4],
            json!({ "signedIn": false, "oidc": false, "oidcName": null }),
        ),
    ];
    for (flags, config) in cases {
        let app = TestApp::with_flags(pool.clone(), flags);
        assert_eq!(
            app.get("/api/auth/config").await.json(),
            config,
            "{flags:?}"
        );
        if config["oidc"] == false {
            for path in [
                "/auth/oidc/login",
                "/auth/oidc/callback?code=c&state=s",
                "/auth/oidc/callback?code=c&code=c",
            ] {
                assert_eq!(answer(&app.get(path).await), (404, String::new()), "{path}");
            }
        }
    }
}
