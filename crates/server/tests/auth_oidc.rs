#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;

use axum::http::header::{LOCATION, SET_COOKIE};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{NOW, ORIGIN_URL, Reply, TestApp, account, at, workspace};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CLEARED: &str = "bauherr-oidc=; Path=/auth/oidc; Max-Age=0; SameSite=Lax; HttpOnly";

struct Provider(MockServer);

impl Provider {
    async fn start() -> Self {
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
            "id_token_signing_alg_values_supported": ["HS256"],
        });
        let answers = [
            ("/.well-known/openid-configuration", discovery),
            ("/jwks", json!({ "keys": [] })),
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

    fn app(&self, pool: PgPool, flags: &[&str]) -> TestApp {
        let issuer = self.0.uri();
        let oidc = [
            "--oidc-issuer",
            issuer.as_str(),
            "--oidc-client-id",
            "bauherr",
            "--oidc-client-secret",
            "s3cret",
            "--e2e-oidc-insecure",
        ];
        TestApp::with_flags(pool, &[&oidc[..], flags].concat())
    }

    fn id_token(&self, nonce: &str, claims: &Value) -> String {
        let now = chrono::Utc::now().timestamp();
        let mut payload = json!({
            "iss": self.0.uri(), "aud": "bauherr", "iat": now, "exp": now + 300, "nonce": nonce,
        });
        for (name, value) in claims.as_object().unwrap() {
            payload[name] = value.clone();
        }
        let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!(
            "{}.{}",
            part(&json!({ "alg": "HS256", "typ": "JWT" })),
            part(&payload)
        );
        let mut mac = Hmac::<Sha256>::new_from_slice(b"s3cret").unwrap();
        mac.update(signed.as_bytes());
        format!(
            "{signed}.{}",
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        )
    }

    /// A whole sign-in: the start, then the callback with what the provider says about the person.
    async fn sign_in(&self, app: &TestApp, id_claims: &Value, userinfo: &Value) -> Reply {
        let (cookie, sent) = start(app).await;
        let token = json!({
            "access_token": "at", "token_type": "Bearer", "id_token": self.id_token(&sent["nonce"], id_claims),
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
async fn start(app: &TestApp) -> (String, HashMap<String, String>) {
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

fn cookies(reply: &Reply) -> Vec<String> {
    let all = reply.headers.get_all(SET_COOKIE);
    all.iter()
        .map(|cookie| cookie.to_str().unwrap().to_owned())
        .collect()
}

fn person(sub: &str, email: &str, roles: &[&str]) -> (Value, Value) {
    let id = json!({ "sub": sub, "realm_access": { "roles": roles } });
    let info = json!({
        "sub": sub, "email": email, "email_verified": true, "realm_access": { "roles": ["bauherr-admin"] },
    });
    (id, info)
}

async fn stored(pool: &PgPool, email: &str) -> Option<(String, Vec<String>)> {
    sqlx::query_as(
        "SELECT a.role, COALESCE(array_agg(w.slug ORDER BY w.slug) FILTER (WHERE w.slug IS NOT NULL), '{}')
         FROM accounts a
         LEFT JOIN memberships m ON m.account_id = a.id
         LEFT JOIN workspaces w ON w.id = m.workspace_id
         WHERE a.email = $1 GROUP BY a.id",
    )
    .bind(email)
    .fetch_optional(pool)
    .await
    .unwrap()
}

async fn signed_in(app: &TestApp, cookie: &str) -> bool {
    app.get_as(cookie, "/api/auth/config").await.json()["signedIn"] == true
}

const ROLES: [&str; 4] = [
    "--oidc-bauherr-role",
    "bauherr-user",
    "--oidc-product-owner-role",
    "product-owner",
];

#[sqlx::test]
async fn a_sign_in_starts_at_the_provider_with_pkce_and_remembers_the_transaction(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &[]);

    let (pair, sent) = start(&app).await;

    let issuer = provider.0.uri();
    assert_eq!(sent["at"], format!("{issuer}/authorize"));
    let expected = [
        ("response_type", "code"),
        ("client_id", "bauherr"),
        ("redirect_uri", "http://localhost:3000/auth/oidc/callback"),
        ("scope", "openid email profile"),
        ("code_challenge_method", "S256"),
    ];
    for (name, value) in expected {
        assert_eq!(sent[name], value, "{name}");
    }
    let transaction = format!("{}.{}.", sent["state"], sent["nonce"]);
    let verifier = pair
        .strip_prefix(&format!("bauherr-oidc={transaction}"))
        .unwrap();
    assert!(verifier.len() >= 43);
    assert_eq!(
        sent["set-cookie"],
        format!("{pair}; Path=/auth/oidc; Max-Age=600; SameSite=Lax; HttpOnly")
    );

    let down = Provider(MockServer::start().await);
    let reply = down.app(pool, &[]).get("/auth/oidc/login").await;
    assert_eq!(
        (
            reply.status.as_u16(),
            reply.headers[LOCATION].to_str().unwrap()
        ),
        (302, "http://localhost:3000/login?error=oidc")
    );
    assert_eq!(cookies(&reply), Vec::<String>::new());
}

#[sqlx::test]
async fn a_sign_in_creates_the_account_and_syncs_role_and_workspaces(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &ROLES);
    workspace(&pool, "acme").await;
    let steps = [
        (
            "s-ok",
            "ok@example.com",
            "bauherr-user",
            Some(json!(["/acme", "nope", 7])),
            "bauherr",
            vec!["acme"],
        ),
        (
            "s-ok",
            "ok@example.com",
            "bauherr-admin",
            None,
            "admin",
            vec!["acme"],
        ),
        (
            "s-ok",
            "ok@example.com",
            "bauherr-user",
            Some(json!([])),
            "bauherr",
            vec![],
        ),
        (
            "s-po",
            "PO@example.com",
            "product-owner",
            Some(json!(["acme"])),
            "product-owner",
            vec![],
        ),
        (
            "s-po",
            "po@example.com",
            "bauherr-admin",
            None,
            "product-owner",
            vec![],
        ),
        (
            "s-po",
            "po@example.com",
            "bauherr-user",
            None,
            "product-owner",
            vec![],
        ),
    ];
    for (step, (sub, email, role, groups, stored_role, workspaces)) in steps.into_iter().enumerate()
    {
        let (id, mut info) = person(sub, email, &[role]);
        if let Some(groups) = groups {
            info["groups"] = groups;
        }

        let reply = provider.sign_in(&app, &id, &info).await;

        assert_eq!(
            (
                reply.status.as_u16(),
                reply.headers[LOCATION].to_str().unwrap()
            ),
            (302, "http://localhost:3000/"),
            "step {step}"
        );
        let set = cookies(&reply);
        assert_eq!(set[0], CLEARED, "step {step}");
        let session = set[1].split(';').next().unwrap();
        assert!(session.starts_with("bauherr-session="), "step {step}");
        assert!(signed_in(&app, session).await, "step {step}");
        let workspaces = workspaces.into_iter().map(str::to_owned).collect();
        assert_eq!(
            stored(&pool, &email.to_lowercase()).await,
            Some((stored_role.to_owned(), workspaces)),
            "step {step}"
        );
    }
    let subjects: Vec<(String, String, bool, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT email, oidc_subject, password_hash IS NULL, oidc_synced FROM accounts ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let issuer = provider.0.uri();
    let expected = [("ok@example.com", "s-ok"), ("po@example.com", "s-po")]
        .map(|(email, sub)| (email.to_owned(), format!("{issuer}|{sub}"), true, at(NOW)));
    assert_eq!(subjects, expected);

    let requests = provider.0.received_requests().await.unwrap();
    let trade = requests
        .iter()
        .find(|request| request.url.path() == "/token");
    let body = String::from_utf8(trade.unwrap().body.clone()).unwrap();
    for field in [
        "grant_type=authorization_code",
        "code=c0de",
        "code_verifier=",
        "client_secret=s3cret",
    ] {
        assert!(body.contains(field), "{field} in {body}");
    }
}

#[sqlx::test]
async fn a_refused_sign_in_goes_back_to_the_login_page_and_changes_no_account(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &ROLES);
    account(&pool, "local@example.com", "bauherr").await;
    let ok = |sub: &str, email: &str| person(sub, email, &["bauherr-user"]);
    let with = |(id, mut info): (Value, Value), name: &str, value: Value| {
        info[name] = value;
        (id, info)
    };
    let cases = [
        (
            "no mapped role",
            person("s-1", "new@example.com", &[]),
            "oidc-role",
        ),
        (
            "email of a local account",
            ok("s-2", "Local@example.com"),
            "oidc-link",
        ),
        (
            "email not verified",
            with(ok("s-3", "new@example.com"), "email_verified", json!(false)),
            "oidc",
        ),
        (
            "verified as text",
            with(
                ok("s-4", "new@example.com"),
                "email_verified",
                json!("true"),
            ),
            "oidc",
        ),
        (
            "no email",
            with(ok("s-5", "new@example.com"), "email", json!(null)),
            "oidc",
        ),
        (
            "userinfo of someone else",
            with(ok("s-6", "new@example.com"), "sub", json!("s-7")),
            "oidc",
        ),
    ];
    for (case, (id, info), code) in cases {
        let reply = provider.sign_in(&app, &id, &info).await;

        assert_eq!(
            (
                reply.status.as_u16(),
                reply.headers[LOCATION].to_str().unwrap()
            ),
            (302, format!("{ORIGIN_URL}/login?error={code}").as_str()),
            "{case}"
        );
        assert_eq!(cookies(&reply), [CLEARED], "{case}");
    }
    let accounts: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT email, oidc_subject FROM accounts")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(accounts, [("local@example.com".to_owned(), None)]);

    let (cookie, sent) = start(&app).await;
    let callbacks = [
        (Some(cookie.as_str()), "code=c0de&state=another".to_owned()),
        (Some(cookie.as_str()), "state=".to_owned() + &sent["state"]),
        (None, format!("code=c0de&state={}", sent["state"])),
        (
            Some("bauherr-oidc=broken"),
            format!("code=c0de&state={}", sent["state"]),
        ),
    ];
    for (cookie, query) in callbacks {
        let path = format!("/auth/oidc/callback?{query}");
        let reply = match cookie {
            Some(cookie) => app.get_as(cookie, &path).await,
            None => app.get(&path).await,
        };
        assert_eq!(
            reply.headers[LOCATION].to_str().unwrap(),
            "http://localhost:3000/login?error=oidc",
            "{query}"
        );
        assert_eq!(cookies(&reply), [CLEARED], "{query}");
    }
}

#[sqlx::test]
async fn an_account_that_lost_its_role_is_refused_and_signed_out_everywhere(pool: PgPool) {
    let provider = Provider::start().await;
    let app = provider.app(pool.clone(), &ROLES);
    let (id, info) = person("s-old", "old@example.com", &["bauherr-user"]);
    let reply = provider.sign_in(&app, &id, &info).await;
    let session = cookies(&reply)[1].split(';').next().unwrap().to_owned();
    assert!(signed_in(&app, &session).await);

    let (id, info) = person("s-old", "old@example.com", &["offline_access"]);
    let reply = provider.sign_in(&app, &id, &info).await;

    assert_eq!(
        reply.headers[LOCATION].to_str().unwrap(),
        "http://localhost:3000/login?error=oidc-role"
    );
    assert!(!signed_in(&app, &session).await);
    let kept = stored(&pool, "old@example.com").await;
    assert_eq!(kept, Some(("bauherr".to_owned(), vec![])));
}
