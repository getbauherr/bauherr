# Slice auth: notes

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `auth/oidc/account.rs#workspace_ids` (TS `auth/oidc/callback/account.ts#tenantsFor`) | The Workspace claim is matched by slug without looking at `archived_at`: a sign-in writes a membership of a deleted Workspace | Add `AND archived_at IS NULL` |
| `auth/oidc/mod.rs#redirect_uri` (TS `lib/oidc.ts#redirectUri`) | `PUBLIC_URL` with a slash at the end gives `//auth/oidc/callback` | Trim the slash, as `Config::public_origin` does |
| `auth/limiter.rs` (TS `lib/login-lock.ts`) | The per-IP count lives in the memory of one process: two servers count apart, a restart forgets | A table, or keep it and say "one server" in the docs |
| `auth/limiter.rs#client_ip` | Every request with fewer `x-forwarded-for` entries than `TRUSTED_PROXY_HOPS` shares the key `ip:unverified`: behind a wrong proxy setting, 10 failures of anyone block password sign-in for all for a minute | Fail the start when the first request shows the mismatch, or key on the socket address |
| `auth/login.rs#check` (Payload `login` operation) | An unknown email is refused without hashing anything: the response time tells whether an account exists | Verify against a fixed dummy hash when no account is found |

## Dropped

High confidence dead; not ported.

| Item | Why |
|---|---|
| `login-lock.ts` queue per email (`withLoginLock`, `MAX_LOGIN_WAITERS`, `LoginBusy` for a full queue) | Existed because Payload rewrote the `sessions` array of the account; a session is a row now. 429 stays for the IP limit only |
| `oidc-session.ts` signed session token (`signSession`, `verifySession`, `typ`/`aud`/`v`), `sessionVersion`, the Payload `AuthStrategy`, cookie `payload-token` | Sessions are opaque tokens in `sessions`; "bump the version" is `DELETE FROM sessions WHERE account_id` |
| Payload REST `/api/bauherren/login`, `logout`, `me`; the API-key header `bauherren API-Key <key>` | Rows 2, 3 and 6 of `api.md`; the personal key is a bearer on `/mcp` only |
| `replaceAgentKey`, `inLiveWorkspace` | Only their definitions exist |
| `resolveAgentKey` throwing `This account is locked.` | Its one caller turned it into the same 401; `resolve_agent_key` answers `None` |
| `A signed-in Bauherr is required.` in `rotateApiKey` / `revokeApiKey` | The `Bauherr` extractor is in front |
| Field access of the `bauherren` collection (a Product owner may change only own harmless fields) | No generic REST any more; the route table decides |
| Random 32-byte password of an account created by OIDC | `password_hash` is `NULL`: such an account has no password to guess |
| Tests of the above: session token cases in `oidc.test.ts`, parallel sign-ins and pool deadlocks in `login-rest.test.ts` / `login-sessions.test.ts`, `refuses a missing Bauherr` in `api-key.test.ts` | They test dropped code |

## Reduce later

Ported; delete when the condition holds.

| Item | Condition |
|---|---|
| Personal API key (`accounts.api_key_hash`, `keys::rotate_api_key`, `revoke_api_key`, `resolve_api_key`, `has_api_key`, routes 86 and 87) | Spec 7, low confidence: fold into agent keys with a scope |
| `password::verify` for PBKDF2 (both forms) and `accounts.password_salt` | `SELECT count(*) FROM accounts WHERE password_hash NOT LIKE '$argon2%'` is 0 |
| Process globals: `limiter::LOGIN_FAILURES`, the proxy warning throttle, the OIDC discovery cache in `oidc/flow.rs` | Move into `AppState` if the integrator wants no globals |
| Functions without a route in this slice: `people::{create, update, assert_another_admin, unlock}`, `keys::{mint_agent_key, list_agent_keys, revoke_agent_key}`, `accounts::find_by_forge_login`, `access::{may_open_request, assignment_of, assignments}` | Whatever the settings, requests, webhook and MCP slices do not call |

## Deviations

| What | Reason |
|---|---|
| No session on a `ProductOwner`, `Bauherr` or `Admin` route answers 401, a wrong role 404 | `api.md` 1.7 and 5. The scaffold test `every_extractor_refuses_until_auth_is_built` (404 for all) is removed from `tests/api.rs` |
| Redirects are 302 | `api.md` rows 4 and 5; Next sent 307 |
| Cookie `bauherr-oidc` holds `state.nonce.verifier`, not JSON | All three are URL-safe text; no percent-encoding needed |
| An ID token is accepted in every algorithm the provider's discovery lists, HS256 with the client secret included | `openidconnect` behaviour; `openid-client` took RS256 only unless configured |
| Userinfo is fetched with `reqwest` and read as raw JSON; ID token claims are read from the verified token's payload | `email_verified` must be exactly `true`; the typed claims of the library would accept less or more |
| The ID token still passes the typed claims of `openidconnect` once, with `accept-rfc3339-timestamps` and `accept-string-booleans` on | The library parses while it reads the token response. A standard claim in yet another JSON type (`address` as text, `name` as a number) fails the sign-in with `error=oidc`; `openid-client` looked at `iss`, `aud`, `exp`, `iat`, `nonce` only |
| OIDC is on with the default `PUBLIC_URL` | TS kept it off and warned `OIDC disabled: PUBLIC_URL is missing or invalid`. `Config::public_url` is a `String` with a default, so "not set" cannot be seen; needs the config owner (see needs). `oidc::missing` gets the fourth branch then, and the cases in `oidc/mod.rs` and `tests/auth.rs` that expect `oidc: true` without `--public-url` change |
| `people::create` checks the email with `auth/email.rs`, a hand-written equal of the expression in Payload's `validations.js`, and refuses with 400 `Please enter a valid email address.` | Payload's field validation is gone; an OIDC sign-in whose email fails it ends in `error=oidc` as before |
| Root `Cargo.toml` gains `aws-lc-rs` (dev-dependency of the server) | The OIDC tests make an RSA key at run time for the RS256 sign-in; no key is committed. It is the TLS provider already in the lock file |
| A failed ID token check forgets the cached discovery document | Key rotation at the provider heals without a restart |
| Sign-in with an empty or unreadable body: 400 `Send the email and the password.` | The TS action let Payload's validation error become a 500 page |
| Routes 86 and 87 are in `api::auth`, answering `FormState` as inline JSON | The slice owns them; no shared `FormState` type exists yet |
| An agent key is found by `key_hash = sha256(token)` in SQL | The hash of 256 random bits; constant-time compare is used where a secret is compared in process (OIDC state, PBKDF2) |
| Expired sessions of an account are deleted at its next sign-in | No sweep job in this slice |
| `updated_at = greatest(now, updated_at + 1 ms)` on every account write | The stale check of `people::update` compares `updated_at`; a fixed clock or two writes in one millisecond must still differ |
| `people::update` refuses the second of two racing writers with 409 `ApiError::Stale` | TS threw a validation error on field `id` with the same sentence |
