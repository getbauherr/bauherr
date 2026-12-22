use std::collections::HashMap;
use std::sync::LazyLock;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use axum::http::header::{LOCATION, SET_COOKIE};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Reply, TestApp};

pub const CLEARED: &str = "bauherr-oidc=; Path=/auth/oidc; Max-Age=0; SameSite=Lax; HttpOnly";
pub const CLIENT_SECRET: &str = "s3cret";

const KEY_ID: &str = "rsa-1";

static KEY: LazyLock<KeyPair> = LazyLock::new(|| KeyPair::generate(KeySize::Rsa2048).unwrap());

/// What signs an ID token: a shared secret (HS256) or the key the provider publishes (RS256).
#[derive(Clone, Copy)]
pub enum Signer {
    Secret(&'static str),
    ProviderKey,
}

fn jwks() -> Value {
    let key = KEY.public_key();
    let part = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    json!({ "keys": [{
        "kty": "RSA", "use": "sig", "alg": "RS256", "kid": KEY_ID,
        "n": part(key.modulus().big_endian_without_leading_zero()),
        "e": part(key.exponent().big_endian_without_leading_zero()),
    }] })
}

/// A wiremock provider of sign-ins: discovery and keys are always there, token and userinfo per sign-in.
pub struct Provider(pub MockServer);

impl Provider {
    pub async fn start() -> Self {
        let server = MockServer::start().await;
        let issuer = server.uri();
        let discovery = json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "userinfo_endpoint": format!("{issuer}/userinfo"),
            "jwks_uri": format!("{issuer}/jwks"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256", "HS256"],
        });
        let answers = [
            ("/.well-known/openid-configuration", discovery),
            ("/jwks", jwks()),
        ];
        for (at, body) in answers {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        Self(server)
    }

    pub fn app(&self, pool: PgPool, flags: &[&str]) -> TestApp {
        let issuer = self.0.uri();
        let oidc = [
            "--oidc-issuer",
            issuer.as_str(),
            "--oidc-client-id",
            "bauherr",
            "--oidc-client-secret",
            CLIENT_SECRET,
            "--e2e-oidc-insecure",
        ];
        TestApp::with_flags(pool, &[&oidc[..], flags].concat())
    }

    pub fn id_token(&self, signer: Signer, nonce: &str, claims: &Value) -> String {
        let now = chrono::Utc::now().timestamp();
        let mut payload = json!({
            "iss": self.0.uri(), "aud": "bauherr", "iat": now, "exp": now + 300, "nonce": nonce,
        });
        for (name, value) in claims.as_object().unwrap() {
            payload[name] = value.clone();
        }
        let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let header = match signer {
            Signer::Secret(_) => json!({ "alg": "HS256", "typ": "JWT" }),
            Signer::ProviderKey => json!({ "alg": "RS256", "typ": "JWT", "kid": KEY_ID }),
        };
        let signed = format!("{}.{}", part(&header), part(&payload));
        let signature = match signer {
            Signer::Secret(secret) => {
                let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
                mac.update(signed.as_bytes());
                mac.finalize().into_bytes().to_vec()
            }
            Signer::ProviderKey => {
                let mut signature = vec![0; KEY.public_modulus_len()];
                let random = SystemRandom::new();
                KEY.sign(
                    &RSA_PKCS1_SHA256,
                    &random,
                    signed.as_bytes(),
                    &mut signature,
                )
                .unwrap();
                signature
            }
        };
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    /// A whole sign-in with an ID token signed with the client secret.
    pub async fn sign_in(&self, app: &TestApp, id_claims: &Value, userinfo: &Value) -> Reply {
        self.sign_in_signed(app, Signer::Secret(CLIENT_SECRET), id_claims, userinfo)
            .await
    }

    /// A whole sign-in: the start, then the callback with what the provider says about the person.
    pub async fn sign_in_signed(
        &self,
        app: &TestApp,
        signer: Signer,
        id_claims: &Value,
        userinfo: &Value,
    ) -> Reply {
        let (cookie, sent) = start(app).await;
        let token = json!({
            "access_token": "at", "token_type": "Bearer", "id_token": self.id_token(signer, &sent["nonce"], id_claims),
        });
        let _token = Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(token))
            .mount_as_scoped(&self.0)
            .await;
        let _userinfo = Mock::given(method("GET"))
            .and(path("/userinfo"))
            .respond_with(ResponseTemplate::new(200).set_body_json(userinfo))
            .mount_as_scoped(&self.0)
            .await;
        let callback = format!("/auth/oidc/callback?code=c0de&state={}", sent["state"]);
        app.get_as(&cookie, &callback).await
    }
}

/// `GET /auth/oidc/login`: the `Cookie` header for the callback and the query sent to the provider.
pub async fn start(app: &TestApp) -> (String, HashMap<String, String>) {
    let reply = app.get("/auth/oidc/login").await;
    assert_eq!(reply.status.as_u16(), 302);
    let cookie = cookies(&reply).remove(0);
    let location = Url::parse(reply.headers[LOCATION].to_str().unwrap()).unwrap();
    let mut sent: HashMap<String, String> = location.query_pairs().into_owned().collect();
    let at = location.origin().ascii_serialization() + location.path();
    sent.insert("at".to_owned(), at);
    sent.insert("set-cookie".to_owned(), cookie.clone());
    let pair = cookie.split(';').next().unwrap().to_owned();
    (pair, sent)
}

pub fn cookies(reply: &Reply) -> Vec<String> {
    let all = reply.headers.get_all(SET_COOKIE);
    all.iter()
        .map(|cookie| cookie.to_str().unwrap().to_owned())
        .collect()
}

pub fn person(sub: &str, email: &str, roles: &[&str]) -> (Value, Value) {
    let id = json!({ "sub": sub, "realm_access": { "roles": roles } });
    let info = json!({
        "sub": sub, "email": email, "email_verified": true, "realm_access": { "roles": ["bauherr-admin"] },
    });
    (id, info)
}

pub async fn signed_in(app: &TestApp, cookie: &str) -> bool {
    app.get_as(cookie, "/api/auth/config").await.json()["signedIn"] == true
}
