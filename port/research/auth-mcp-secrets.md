# Research: auth, MCP, secrets in Rust (axum)

Date 2026-12-22. Versions from crates.io API (max_stable_version), docs checked on docs.rs / GitHub main.

## Current TS behaviour to preserve (apps/server/src)

- Session: stateless HS256 cookie `bauherr-session`, 14 d, claim `v` = per-user version (revocation by bumping `v`) (`lib/oidc-session.ts`).
- OIDC: code + PKCE S256, state, nonce, scope `openid email profile`, role/workspace sync from claims (`lib/oidc.ts`).
- Secrets at rest: `enc:v1:` + base64(iv12 | tag16 | ciphertext), AES-256-GCM, key = SHA-256(`ENCRYPTION_KEY`), `*_FILE` env convention (`lib/secrets.ts`).
- Agent keys: `bha_` + 32 random bytes hex, stored as SHA-256 hex + 8-char prefix, `revokedAt` (`lib/api-key.ts`).
- Webhooks: GitHub `sha256=` HMAC over raw body; GitLab plain token, both constant-time (`core/hooks/verify.ts`).

## Decision table

| Need | Pick | Version (released) | Why | Rejected |
|---|---|---|---|---|
| OIDC login | `openidconnect` | 4.1.0 (2026-10-31) | Discovery, PKCE, nonce, ID-token signature/aud/iss/exp checks, at_hash helper; typed. Maintained (ramosbugs). | `axum-login`+`oauth2` (0.19.0): no ID-token validation, OIDC is DIY. Hand-rolled with `jsonwebtoken` 12.0.0: JWKS fetch/rotation/alg checks are the risky part, don't. `oauth2` 5.0.0 alone: same gap. |
| HTTP client for OIDC | `reqwest` (pulled by openidconnect default feature `reqwest`, `rustls-tls`) | use the version openidconnect re-exports (`openidconnect::reqwest`) | Avoids a second reqwest; redirects must be disabled (SSRF). Same client later serves forge adapters. | `curl`, `ureq` |
| Sessions | Hand-written `sessions` table, opaque id cookie | - (sqlx 0.9.1, 2026-11-18) | ~50 lines, one table, revocation = `DELETE`, no extra deps, session row carries `user_id`, `expires_at`, `csrf`. | `tower-sessions` 0.15.0 (2026-02-01) + `tower-sessions-sqlx-store` 0.16.0 (2026-11-11): works, but 2 crates + `rmp-serde` + own schema/migration (`store.migrate()`) outside our hand-written schema, store tracks different cadence than core. `axum-login` 0.19.0: user/permission abstraction we do not need. Stateless signed cookie (today): no real logout/revocation without the `v` hack. |
| CSRF (same-origin SPA + JSON API) | No crate. `SameSite=Lax` cookie + `Origin` check middleware on non-GET + require `Content-Type: application/json` | - | Browser sends `Origin` on every cross-site POST; JSON content type cannot be sent cross-site without CORS preflight; no CORS layer = no cross-origin reads. GETs never mutate. | `axum_csrf` 0.12.0 (token cookies, extra deps, built for form posts), `tower-csrf` 0.1.0 (603 downloads, immature). |
| Password hashing (only if local accounts stay) | `argon2` | 0.6.0 (2026-08-27) with `password-hash` 0.6.1 | RustCrypto, Argon2id default, PHC string, 98M downloads. Needs feature `getrandom` for salt. | `bcrypt`, `scrypt`. Prefer OIDC-only: then no dependency. Decide with the auth owner. |
| API tokens | 32 random bytes (`getrandom`) hex with `bha_` prefix; store SHA-256 hex; lookup by hash in SQL | `sha2` 0.11.3 (2026-11-30), `getrandom` 0.4.4 | High-entropy token, so a fast hash is correct (no argon2). DB lookup by hash needs no compare; if comparing in Rust use `constant_time_eq`. Matches today's format, so import keeps keys valid. | argon2 for tokens (slow, pointless at 256 bit entropy), JWT tokens (no revocation). |
| Constant-time compare | `hmac::Mac::verify_slice` for MACs; `constant_time_eq` 0.6.2 (2026-11-25) for the rest | `hmac` 0.13.0 (2026-03-29) | `verify_slice` is already constant-time; `constant_time_eq` is tiny, no deps. | `subtle` 2.6.1 (last release 2024-06, stable but older; fine if already transitive). |
| Secrets at rest | `aes-gcm` | 0.11.1 (2026-08-21), feature `getrandom` | Same algorithm as today (AES-256-GCM) so existing `enc:v1:` values can be decrypted by the importer. RustCrypto, 267M downloads. | `chacha20poly1305` 0.11.0 (2026-08-05): equally good (and nonce-misuse margin is not different), but would force a re-encrypt format change for nothing; keep as fallback. `ring`, `age`, `sodiumoxide` (unmaintained). |
| Webhook HMAC | `hmac` + `sha2` | 0.13.0 / 0.11.3 | `verify_slice` constant-time. GitLab token: compare SHA-256 digests with `constant_time_eq`. | hand-rolled hex compare. |
| Random bytes | `getrandom` (direct) | 0.4.4 (2026-12-07) | Tokens/session ids need only bytes; avoids pulling `rand` 0.10.5 API surface. | `rand` (fine, but unneeded). |
| Encoding | `base64` 0.23.1, `hex` 0.4.3 (2021, frozen but trivial) | | Or format hex by hand and skip `hex`. | |
| MCP server | `rmcp` | 3.17.0 (2026-12-22) | Official SDK (modelcontextprotocol/rust-sdk). Streamable HTTP server is a Tower service (`route_service`), `#[tool]` macros, schemars 1.x schemas. | Hand-written JSON-RPC over axum: drift against spec revisions (SDK implements MCP 2026-07-28, compatible back to 2025-11-25). |
| Tool schemas | `schemars` | 1.2.3 (2026-10-12) | Required by rmcp (^1.0); `#[derive(JsonSchema)]` on param structs. | schemars 0.8 (rmcp 3 needs 1.x). |
| Sessions/auth for MCP | Bearer agent key (`bha_...`) via axum `route_layer` middleware, identity in request extensions | - | Agents already use agent keys (workspace scoped). `rmcp` `auth` feature is OAuth *client* side (docs/OAUTH_SUPPORT.md) - not needed. | Full MCP OAuth resource-server (RFC 9728 metadata, DCR): add only if a hosted MCP client without static header support is required. |

## Code sketches (idiomatic, minimal)

### OIDC login (openidconnect 4.1)

```rust
use openidconnect::{core::*, reqwest, *};

pub struct Oidc { client: /* CoreClient with endpoints set */ _, http: reqwest::Client }

// startup (retry/lazy; keeps server booting if IdP is down)
let http = reqwest::ClientBuilder::new().redirect(reqwest::redirect::Policy::none()).build()?;
let meta = CoreProviderMetadata::discover_async(IssuerUrl::new(issuer)?, &http).await?;
let client = CoreClient::from_provider_metadata(meta, ClientId::new(id), Some(ClientSecret::new(secret)))
    .set_redirect_uri(RedirectUrl::new(format!("{public_url}/auth/oidc/callback"))?);

// GET /auth/oidc/login
let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
let (url, state, nonce) = client
    .authorize_url(CoreAuthenticationFlow::AuthorizationCode, CsrfToken::new_random, Nonce::new_random)
    .add_scope(Scope::new("email".into())).add_scope(Scope::new("profile".into()))  // openid is implicit
    .set_pkce_challenge(challenge).url();
// persist (state, nonce, verifier.secret()) in a short-lived row/cookie (HttpOnly, SameSite=Lax, 10 min) -> redirect

// GET /auth/oidc/callback?code&state
// 1. state from query == stored state (constant-time), else 400. Delete the row (single use).
let tok = client.exchange_code(AuthorizationCode::new(code))?
    .set_pkce_verifier(PkceCodeVerifier::new(stored_verifier))
    .request_async(&http).await?;
let id = tok.id_token().ok_or(Err::NoIdToken)?;
let claims = id.claims(&client.id_token_verifier(), &Nonce::new(stored_nonce))?; // sig, iss, aud, exp, nonce
// optional at_hash check (see docs); require claims.email_verified() if matching on email
// 2. map claims -> user (sub + issuer is the key, email only for first link), create session
```

Role/workspace claim mapping (`OIDC_WORKSPACE_CLAIM`, `OIDC_BAUHERR_ROLE`): read extra claims via a custom `AdditionalClaims` type, or from userinfo; keep as pure functions (port `roleFrom`, `syncFrom`).

### Sessions (hand-written)

```sql
create table sessions (
  id_hash bytea primary key,          -- sha256(cookie value)
  user_id bigint not null references users(id) on delete cascade,
  expires_at timestamptz not null,
  created_at timestamptz not null default now()
);
create index on sessions(expires_at);
```

```rust
fn new_token() -> String { let mut b = [0u8; 32]; getrandom::fill(&mut b).unwrap(); hex(&b) }
// Set-Cookie: bauherr-session=<token>; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=1209600
// lookup: select user from sessions join users where id_hash = sha256(token) and expires_at > now()
// logout / disable user / password reset: delete from sessions where user_id = $1
// cleanup: tokio interval task `delete from sessions where expires_at < now()`
// sliding expiry: update expires_at at most once per hour (avoid write per request)
```

Axum extractor `CurrentUser: FromRequestParts<AppState>` reads cookie (`axum_extra::extract::CookieJar`, axum-extra 0.12.7) and queries. Hash the cookie in DB so a DB leak does not yield live sessions.

### CSRF middleware

```rust
async fn same_origin(State(s): State<AppState>, req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        let ok = req.headers().get(ORIGIN).and_then(|o| o.to_str().ok())
            .is_some_and(|o| o == s.public_origin);          // "https://host", exact match
        let json = req.headers().get(CONTENT_TYPE).and_then(|c| c.to_str().ok())
            .is_some_and(|c| c.starts_with("application/json"));
        if !(ok && json) { return StatusCode::FORBIDDEN.into_response(); }
    }
    next.run(req).await
}
```

Apply to the cookie-authenticated `/api` router only. Webhooks (signature auth) and `/mcp` (bearer) are outside it. Fallback when `Origin` missing: compare `Sec-Fetch-Site: same-origin`; otherwise reject. Do not enable a CORS layer.

### Secrets at rest (aes-gcm 0.11)

```rust
use aes_gcm::{aead::{Aead, Generate, Key, KeyInit}, Aes256Gcm, Nonce};

const PREFIX: &str = "enc:v2:";   // v1 = legacy TS layout iv|tag|ct

pub struct Vault { keys: Vec<(u8, Aes256Gcm)> }  // first = current

pub fn encrypt(&self, plain: &[u8]) -> String {
    let (kid, c) = &self.keys[0];
    let nonce = Nonce::generate();                       // 96-bit random; fine below ~2^32 msgs per key
    let ct = c.encrypt(&nonce, aes_gcm::aead::Payload { msg: plain, aad: &[*kid] })?; // ct||tag
    format!("{PREFIX}{kid}:{}", B64.encode([nonce.as_slice(), &ct].concat()))
}
```

- Key rotation: ciphertext carries a key id; `ENCRYPTION_KEYS="2:<b64>,1:<b64>"` (first encrypts, all decrypt); a `bauherr rewrap` CLI subcommand re-encrypts rows to the first key; remove the old key afterwards.
- Key derivation: keep SHA-256(`ENCRYPTION_KEY`) only for the legacy v1 reader (importer needs it). New keys are 32 random bytes base64; load via `*_FILE` convention (read file, trim).
- Legacy v1 import: layout is iv(12)|tag(16)|ct; RustCrypto expects ct||tag. Reorder: `ct_tag = [ct, tag].concat()`. Decrypt once in the import tool and write v2.
- Use AAD = table.column.row_id if rows must not be swappable (cheap, recommended for connection credentials).
- Wrap plaintext in `secrecy::SecretString`/`zeroize` only if the audit demands it; otherwise skip (fewer deps).

### API token mint/verify

```rust
let token = format!("bha_{}", hex(&random32()));
let hash = Sha256::digest(token.as_bytes());              // store bytea
// verify: select ... from agent_keys where key_hash = $1 and revoked_at is null  (then update last_used_at)
```

### Webhook verify

```rust
use hmac::{Hmac, KeyInit, Mac}; use sha2::Sha256;
fn github_ok(secret: &[u8], raw: &[u8], header: Option<&str>) -> bool {
    let Some(sig) = header.and_then(|h| h.strip_prefix("sha256=")).and_then(|h| hex_decode(h)) else { return false };
    let mut m = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    m.update(raw);
    m.verify_slice(&sig).is_ok()
}
fn gitlab_ok(secret: &str, token: Option<&str>) -> bool {
    token.is_some_and(|t| constant_time_eq::constant_time_eq(&Sha256::digest(t), &Sha256::digest(secret)))
}
```

Handler takes `body: Bytes` (raw, before any JSON parse) and the header. Cap body with `DefaultBodyLimit`.

### MCP server (rmcp 3.17, streamable HTTP in axum)

Cargo: `rmcp = { version = "3.17", features = ["server", "macros", "transport-streamable-http-server"] }` (`server`, `macros` are default; `schemars` comes with `server`), plus `schemars = "1"` for derive.

```rust
#[derive(Clone)] struct Bauherr { st: AppState }

#[derive(Deserialize, JsonSchema)] struct SubmitRequest { workspace: String, title: String, body: String }

#[tool_router(server_handler)]
impl Bauherr {
    #[tool(description = "Submit a request to a workspace")]
    async fn submit_request(
        &self,
        Parameters(p): Parameters<SubmitRequest>,
        Extension(parts): Extension<http::request::Parts>,   // injected by rmcp on POST
    ) -> Result<String, rmcp::ErrorData> {
        let who = parts.extensions.get::<AgentIdentity>().ok_or_else(|| ErrorData::invalid_request("no identity", None))?;
        // authorize who against p.workspace here, then call the same service fn the REST API uses
        ...
    }
}

let cfg = StreamableHttpServerConfig::default()
    .with_legacy_session_mode(false)    // stateless: no in-memory session map, scales and restarts cleanly
    .with_json_response(true)
    .with_allowed_hosts([public_host]);  // default allows only localhost -> 403 behind a proxy otherwise (verify exact setter name)
let mcp = StreamableHttpService::new(move || Ok(Bauherr { st: st.clone() }), LocalSessionManager::default().into(), cfg);

let app = Router::new()
    .nest_service("/mcp", mcp)
    .route_layer(from_fn_with_state(st.clone(), bearer_agent_key)); // inserts AgentIdentity into req.extensions_mut()
```

Bearer middleware: parse `Authorization: Bearer bha_...`, hash, look up; on failure return 401 with `WWW-Authenticate: Bearer`. Identity reaches tools via `Parts.extensions` (rmcp copies the request Parts into the request context; the upstream example does NOT do this, only gates).

Tools call the same domain functions as the REST handlers (one service layer, two thin adapters). Keep tool count small and descriptions short.

## Pitfalls

- rmcp releases almost daily (3.13 on 12-09, 3.17 on 12-22; major 3 recent): pin exact (`=3.17.0`) in `Cargo.toml`, bump deliberately, re-run the MCP integration test. API names above (config builder methods, `Extension<Parts>`) came from main-branch docs/README; compile a spike first.
- rmcp default `allowed_hosts` = localhost only: behind a reverse proxy every request is rejected until the public host is added. Origin check is off unless `allowed_origins` is set or `enforce_origin_validation()` is called: enable it (DNS rebinding).
- rmcp `legacy_session_mode` defaults to true (stateful sessions held in memory, lost on restart). Disable for a stateless server.
- Do not mount `/mcp` under the CSRF/cookie middleware; agents have no cookies and no `Origin`.
- aes-gcm 0.11 changed the API (`Generate::generate()`, feature `getrandom` needed); older blog snippets using `OsRng` and 0.10 do not compile. Random 96-bit nonces: fine for a secrets table; do not reuse for bulk data.
- RustCrypto tag position differs from node (`ct||tag` vs `iv|tag|ct`): wrong reorder shows up as auth failure on every legacy row, so test the importer against real `enc:v1:` samples.
- openidconnect: disable redirects on the HTTP client; verify `state` yourself (the crate does not); discovery at startup fails the boot if the IdP is down: make it lazy with cache + retry. Match users on `(iss, sub)`, never on unverified email. Reject ID tokens when `email_verified` is false if email is used for first-link.
- `SameSite=Lax` still sends the cookie on top-level GET navigations: never mutate on GET (logout is POST).
- Cookie `Secure` breaks `http://localhost` dev in some browsers: derive from `PUBLIC_URL` scheme.
- Keep API token compare in SQL (hash lookup); do not `==` secrets in Rust; GitLab webhook token compare via digest, as today.
- `tower-sessions` stores bring their own table + migrate call, which conflicts with a hand-written migration set; one more reason for the hand-written session table.
- Rate-limit login callback and token endpoints (`tower_governor` or a per-IP counter in Postgres); not researched in depth here.
- `hex` crate is unmaintained since 2021 (works); prefer a 6-line helper.

## Dependency budget (this topic)

`openidconnect` (brings reqwest/oauth2/jsonwebtoken-like internals), `aes-gcm`, `hmac`, `sha2`, `getrandom`, `constant_time_eq`, `rmcp`, `schemars`, `axum-extra` (cookies), optional `argon2`. Everything else hand-written.
