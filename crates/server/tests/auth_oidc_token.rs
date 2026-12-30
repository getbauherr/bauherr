#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::header::LOCATION;
use common::oidc::{CLEARED, CLIENT_SECRET, Provider, Signer, cookies, person, signed_in};
use serde_json::json;
use sqlx::PgPool;

const DISCOVERY: &str = "/.well-known/openid-configuration";

async fn accounts(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT email FROM accounts ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn asked_for(provider: &Provider, path: &str) -> usize {
    let requests = provider.0.received_requests().await.unwrap();
    let asked = requests.iter().filter(|request| request.url.path() == path);
    asked.count()
}

#[sqlx::test]
async fn a_sign_in_takes_a_token_of_the_provider_key_and_profile_claims_of_any_type(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &[]);
    let cases = [
        (
            "signed with the published key",
            Signer::ProviderKey,
            "key@example.com",
            json!({}),
        ),
        (
            "profile claims as text",
            Signer::Secret(CLIENT_SECRET),
            "text@example.com",
            json!({
                "updated_at": "2026-11-19T10:00:00Z",
                "phone_number_verified": "true",
                "email": "text@example.com",
                "email_verified": true,
            }),
        ),
    ];
    for (case, signer, email, profile) in cases {
        let (mut id, info) = person(email, email, &[]);
        for (name, value) in profile.as_object().unwrap() {
            id[name] = value.clone();
        }

        let reply = provider.sign_in_signed(&app, signer, &id, &info).await;

        assert_eq!(
            reply.headers[LOCATION].to_str().unwrap(),
            "http://localhost:3000/",
            "{case}"
        );
        let session = cookies(&reply)[1].split(';').next().unwrap().to_owned();
        assert!(signed_in(&app, &session).await, "{case}");
    }
    assert_eq!(
        accounts(&pool).await,
        ["key@example.com", "text@example.com"]
    );
    assert_eq!(asked_for(&provider, "/jwks").await, 1);
    assert_eq!(asked_for(&provider, DISCOVERY).await, 1);
}

#[sqlx::test]
async fn a_token_that_does_not_verify_is_refused_and_the_provider_is_read_again(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &[]);
    let ours = Signer::Secret(CLIENT_SECRET);
    let past = chrono::Utc::now().timestamp() - 600;
    let cases = [
        ("another secret", Signer::Secret("another"), json!({})),
        ("another nonce", ours, json!({ "nonce": "another" })),
        ("another audience", ours, json!({ "aud": "someone-else" })),
        (
            "another issuer",
            ours,
            json!({ "iss": "https://elsewhere.example" }),
        ),
        ("expired", ours, json!({ "iat": past - 300, "exp": past })),
    ];
    for (step, (case, signer, wrong)) in cases.into_iter().enumerate() {
        let (mut id, info) = person("s-1", "new@example.com", &[]);
        for (name, value) in wrong.as_object().unwrap() {
            id[name] = value.clone();
        }

        let reply = provider.sign_in_signed(&app, signer, &id, &info).await;

        assert_eq!(
            reply.headers[LOCATION].to_str().unwrap(),
            "http://localhost:3000/login?error=oidc",
            "{case}"
        );
        assert_eq!(cookies(&reply), [CLEARED], "{case}");
        assert_eq!(asked_for(&provider, DISCOVERY).await, step + 1, "{case}");
    }
    assert_eq!(accounts(&pool).await, Vec::<String>::new());
    assert_eq!(asked_for(&provider, "/userinfo").await, 0);
}
