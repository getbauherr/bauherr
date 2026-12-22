# Spec: lib-auth-api (apps/server lib, proxy, HTTP routes, MCP, Payload shell)

Paths relative to `apps/server/` unless noted. Port target: axum + sqlx + tokio.

## 1. Purpose and inventory

Purpose: everything between the HTTP edge and the data: sign-in (password, OIDC), sessions, API/agent keys, roles and tenant scoping, secret encryption, the agentgateway (LLM proxy) control plane, knowledge index, price catalog, workspace archive/purge, webhook/upload/file HTTP routes, and the MCP server agents use.
Out of scope but coupled (own specs): `src/core/**` (engine, tools bodies), `src/collections/**` (schema/hooks, read only where auth-relevant), `src/app/(app)/**` (UI, server actions).

| Path | Lines | Role |
|---|---|---|
| src/lib/secrets.ts | 28 | `secret(name)` env/_FILE reader; AES-256-GCM `encrypt/decrypt/isEncrypted` |
| src/lib/oidc.ts | 162 | OIDC config gate, claim to role/workspace mapping, PKCE begin/finish via `openid-client` |
| src/lib/oidc-session.ts | 97 | `bauherr-session` HS256 cookie sign/verify, lock check, Payload `oidcStrategy` |
| src/lib/login-lock.ts | 91 | per-email sign-in queue, per-IP failure limiter, client IP from XFF |
| src/lib/people.ts | 78 | roles, rank, tenancy, product-owner assignments, small helpers |
| src/lib/person.ts | 4 | `personOf(user)` actor string (email) |
| src/lib/api-key.ts | 116 | personal API key (Payload built-in) + agent keys (`bha_`, sha256) |
| src/lib/connection.ts | 86 | `ConnectionInput` (decrypts secret), `webOrigin`, GitHub-App detection, config validation |
| src/lib/adapters.ts | 81 | `backendFor`/`gitToken`/`verifyForge`: builds forge backend, GitHub App token cache, fake forge switch |
| src/lib/forge.ts | 22 | `forgeOf(payload, product)` (unused, see 7) |
| src/lib/fake-forge.ts | 87 | seeded in-memory FakeBackend for e2e |
| src/lib/fake-guard.ts | 9 | refuses fakes in production unless `BAUHERR_TEST_BUILD=1` |
| src/lib/gateway.ts | 115 | re-export hub; `DEFAULT_MODEL_BY_TIER`, `tierModels`, `completeCheap`, `verifyProvider`, public URL |
| src/lib/gateway-admin.ts | 144 | agentgateway admin API client: workspace + session API keys, budget, spend query |
| src/lib/gateway-config.ts | 201 | managed edits of gateway `config.yaml`, render workspace models |
| src/lib/gateway-files.ts | 41 | provider secret files under `GATEWAY_CONFIG_DIR` (0600) |
| src/lib/gateway-health.ts | 39 | gateway readiness + request-log migration probe, stores `instance_state.gateway` |
| src/lib/gateway-usage.ts | 78 | read `request_logs` of the gateway DB; prune by retention |
| src/lib/providers/*.ts (17 files) | 340 | 15 provider presets: how a Connection renders into a gateway model entry |
| src/lib/prices.ts | 219 | price catalog refresh task logic, state in `instance_state` |
| src/lib/price-catalog.ts | 151 | catalog conversion, plausibility guards, price-change diff |
| src/lib/knowledge.ts | 268 | markdown chunking, forge repo indexing into `knowledge_chunks`, FTS search |
| src/lib/workspace-delete.ts | 294 | archive/restore/purge of a Workspace |
| src/lib/settings-guards.ts | 53 | delete/ownership guards for settings actions |
| src/lib/path-sets.ts | 37 | parse/format "name: glob, glob" gate path sets |
| src/lib/health.ts | 34 | stale scheduled-task detection for `/api/health` |
| src/lib/db-pool.ts | 14 | pool options from env, `envInt` |
| src/lib/db-session.ts | 3 | type guard for Payload drizzle sessions |
| src/lib/schedule.ts | 17 | Payload task schedule wrapper (queue `poll`) |
| src/lib/retro-settings.ts | 3 | `factoryRepo()` |
| src/proxy.ts | 25 | Next 16 proxy: legacy `?tab=` ticket redirect, `/admin` gate |
| next.config.ts | 14 | Next/Payload config |
| src/app/(payload)/{layout.tsx 21, admin/[[...segments]]/page.tsx 15, admin/importMap.js 16, api/[...slug]/route.ts 9} | 61 | Payload admin UI + REST catch-all |
| src/app/api/** (16 route.ts) | 575 | HTTP routes, section 2.4 |
| src/app/mcp/route.ts | 84 | MCP server (Streamable HTTP, stateless) |
| src/core/run/mcp/*.ts (13 files) | 653 | MCP registry + 10 tool definitions (read for this spec; semantics of run/lease/submit live in kernel spec) |
| (read for auth, owned elsewhere) src/payload.config.ts 67, src/collections/{bauherren,bauherren-hooks,access,agent-keys,seal,locks}.ts, src/app/(app)/auth/oidc/{login,callback}/route.ts + callback/account.ts, src/app/(app)/lib/{session,conversation-access,unauthorized,change-tables}.ts, src/core/views/request-access.ts | | auth wiring |

## 2. Public surface

### 2.1 Auth and identity

**Credentials accepted by the server (all resolve to a `bauherren` row):**

| # | Carrier | Verifier | Notes |
|---|---|---|---|
| 1 | Cookie `bauherr-session` | `verifySession` HMAC, then row `sessionVersion` match, then not locked | OIDC and (per docs) UI sessions; strategy name `oidc` |
| 2 | Cookie `payload-token` (name `${cookiePrefix}-token`) | Payload local-JWT (password login; JWT TTL `tokenExpiration = SESSION_TTL_S`) | set by `/api/bauherren/login` and server action `login`; Payload keeps a `sessions` array per user (parallel logins race, hence the login queue) |
| 3 | `Authorization: bauherren API-Key <key>` | Payload `useAPIKey` (fields `enableAPIKey`, `apiKey`, `apiKeyIndex`) | personal key; MCP "person" access |
| 4 | `Authorization: Bearer bha_<64 hex>` (MCP only) | sha256 lookup in `agent_keys.key_hash` | agent key, bound to one workspace |
| 5 | `Authorization: Bearer <personal key>` (MCP only) | rewrapped to `bauherren API-Key <token>` then Payload `auth` | |
| 6 | URL tokens (no session): upload token, HMAC file/picture tokens, webhook signature, alert bearer secret | per route, 2.4 | |

Evidence for precedence: test "a session cookie plus a locked API key authenticates as the cookie user" (account-lock.test.ts).

**Account lock** (`oidc-session.ts`): `isLocked(lockUntil) = lockUntil && lockUntil > now`. `accountLocked(payload,id)` = row missing OR locked (a failed read counts as locked). Lock fields are Payload's `lockUntil`/`loginAttempts` (Payload defaults, not configured here; verify against Payload 3 defaults maxLoginAttempts 5, lockTime 10 min). Locked account is refused for: cookie strategy (returns `user:null`), agent key resolve (throws `ACCOUNT_LOCKED='This account is locked.'`; MCP turns it into 401), API key (afterRead hook `refuseLockedCredential`: only when `!req.user` and request `carriesPayloadCredential` = `authorization` matches `^(bauherren API-Key|JWT|Bearer) ` or cookie `payload-token=`; marks `lockedRequests` WeakSet<Headers>, throws). A session works again when the lock ends.

**Session cookie `bauherr-session`:**
- Token: `b64url(header {"alg":"HS256","typ":"JWT"}).b64url(claims).b64url(HMAC-SHA256(header.claims, PAYLOAD_SECRET))`. Claims: `{id, v, typ:'bauherr-session', aud:'bauherr', exp}`; `exp = now_s + SESSION_TTL_S`; `SESSION_TTL_S = 14*86400`.
- Verify: three parts, constant-time MAC compare (length check first), claims zod-parsed (`typ`, `aud` literals), `exp*1000 > now`.
- Strategy: cookie parse by `;\s*` split + prefix; row via `findByID`; reject if `doc.sessionVersion !== v`; reject if locked; user = row + `collection:'bauherren'`, `_strategy:'oidc'`.
- Cookie attrs set on OIDC callback: HttpOnly, SameSite=Lax, Secure iff `PUBLIC_URL` starts `https:`, Path `/`, Max-Age 14d.
- `sessionVersion` (int, default 0, not writable via API): incremented on UI logout (`logout` action) and on OIDC refusal of a role-less existing account. Increment = revokes all bauherr-session cookies of the account. Logging out of `/admin` does not.

**Password login:**
- `POST /api/bauherren/login` (custom endpoint on collection; Payload path `/api/bauherren/login`) body JSON `{email,password}` (non-strings become `''`). Flow: `signInWithPassword(payload,email,password,clientIp(headers))`.
- Response 200: `{message: t('authentication:passed'), ...payloadLoginResult}` (contains `user`, `token`, `exp`) plus `Set-Cookie` from `generatePayloadCookie`. 401 Payload "email or password incorrect" shape `{errors:[{message}]}`; `LoginBusy` gives 429 `{errors:[{message: t('error:emailOrPasswordIncorrect')}]}` (generic, deliberately same text as wrong password).
- `login-lock.ts`: (a) `ipBlocked(ip)`: `failures[ip].n >= LOGIN_IP_MAX_ATTEMPTS(10)` within `IP_WINDOW_MS=60000` since first failure (window is fixed from first failure, not sliding) throws `LoginBusy` before queue. (b) `withLoginLock(email)`: key = trim+lowercase; in-process promise chain per key; `MAX_LOGIN_WAITERS=5` running+waiting, the 6th throws `LoginBusy`; chain continues even if predecessor failed (`then(fn,fn)`); queue/wait maps cleaned in finally. (c) only status-401 failures count toward IP (`ipFailed`); successes never; failures map GC when size > 10000 (drops expired). (d) if Payload returns no token: throws status-401 error.
- `clientIp(headers, hops=TRUSTED_PROXY_HOPS)`: `hops==0` returns undefined (IP limit off, boot warning in payload.config.ts); parts = `x-forwarded-for` split `,` trim non-empty; `parts.length >= hops` returns `parts[len-hops]` else returns `'ip:unverified'` (shared bucket) and warns at most every 10 min with text "login IP key: request had N x-forwarded-for entries, TRUSTED_PROXY_HOPS=M; check the proxy chain".
- Per-process state only; multiple replicas need shared state (docs/auth.md).
- First local account (no OIDC context, zero `bauherren` rows) is forced to `role='admin'` (`shapeAccount`).

**OIDC (`oidc.ts`, routes `/auth/oidc/login`, `/auth/oidc/callback`):**
- Enabled iff `OIDC_ISSUER` is https (http allowed only when `BAUHERR_E2E_OIDC_INSECURE=1` and fakes allowed), `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` (via `secret()`), `PUBLIC_URL` all set. `oidcMissing()` returns the first missing name; routes answer 404 when disabled; one warning logged naming the variable (only if `OIDC_ISSUER` set).
- Flow: discovery cached in module promise (reset on failure); `ClientSecretPost`; authorization code + PKCE S256 + `state` + `nonce`, scope `openid email profile`, redirect `${PUBLIC_URL}/auth/oidc/callback`. Transaction `{state,nonce,verifier}` stored as JSON in cookie `bauherr-oidc` (HttpOnly, Lax, Secure iff https, Path `/auth/oidc`, Max-Age 600); deleted on callback (success or fail).
- Callback: `authorizationCodeGrant(... idTokenExpected:true)`, then `fetchUserInfo(access_token, sub)`; claims = `{...userinfo, ...idToken}` (ID token wins; userinfo failure fails the login). `emailOk`: `email` non-empty string and `email_verified === true` exactly. Any exception: log `oidc_callback_failed <name>: <message>` (no tokens/claims), redirect `/login?error=oidc`.
- `signInAccount(claims)`: email lowercased; subject `"${iss}|${sub}"`. Lookup by `oidcSubject`; if none, by email. `resolveAccount`: subject hit = login; email hit w/o subject = refuse (`/login?error=oidc-link`, never auto-link); none = create. `syncFrom(claims)`: `role` only if `OIDC_BAUHERR_ROLE` set or role claim is an array; `slugs` only if workspace claim is an array. If `OIDC_BAUHERR_ROLE` set and role unmapped: existing subject account gets `sessionVersion+1`, log `oidc_login_refused`, redirect `/login?error=oidc-role`, nothing created. Role mapping (`claimedRole`, claim path default `realm_access.roles`, dot path): contains `OIDC_ADMIN_ROLE`(default `bauherr-admin`) => admin; else contains `OIDC_PRODUCT_OWNER_ROLE` (if set) => product-owner; else if `OIDC_BAUHERR_ROLE` unset or contained => bauherr; else undefined. `resyncRole(stored, claimed)`: stored product-owner stays product-owner (never raised). Tenants: slugs from `OIDC_WORKSPACE_CLAIM` (default `groups`, leading `/` stripped) matched against `workspaces.slug`; unknown slugs ignored; present-but-empty claim sets tenants `[]`; absent claim leaves tenants. Writes `{role?, tenants?, oidcSubject, oidcSynced: now}`; create adds random 32-byte hex password and `context.oidc=true` (so first-account-admin rule does not fire). Never touches `assignments`. Success: Set `bauherr-session`, redirect `${PUBLIC_URL}/`.
- Button label `oidcDisplayName()`: `OIDC_DISPLAY_NAME` or issuer host.

**Roles and authorization (`people.ts`, `collections/access.ts`):**
- `ROLES = ['admin','bauherr','product-owner']`, `RANK admin 3, bauherr 2, product-owner 1`. `isBauherr` = rank >= 2 (admin or bauherr). `isProductOwner` = role === product-owner. `isAdmin` (access.ts) = role === admin. `bauherrOnly` = `isBauherr(req.user)`.
- `tenantIds(user)` = ids of `user.tenants[].tenant`. `mayWorkIn(user, ws)` = admin OR ws in tenants.
- `assignmentOf(user, ws)`: only for product-owner; row from `assignments[]` with `workspace==ws`; scope `workspace` = all products, `products` = listed product ids (empty list grants nothing).
- Product owner invariants (hooks, port to DB constraints or service code): tenants always equal to the assignment workspaces in order; at most one assignment per workspace; assigned products must belong to that assignment's workspace; a non-product-owner cannot have assignments (clearing on role change); a product owner cannot have an API key (`enableAPIKey` forced false, error if asked); a product owner may update only `uiPrefs`, `password`, `githubLogin` (+ `updatedAt/createdAt`) on own account; `githubLogin` unique case-insensitive across comma separated logins (`loginsOf`); updates take advisory lock `pg_advisory_xact_lock(144, accountId)` then compare `updatedAt` (optimistic: "This account changed while you were editing it. Reload and try again."); `role`, `assignments`, `oidcSubject` writable by admin only; `sessionVersion`, `oidcSynced` not writable via API.
- Bauherren collection access: `admin`/create/delete = admin; read/update = admin all, else own row only.
- `assertAnotherAdmin(id)`: refuses with "Add another Admin first" if no other admin exists.
- Workspace membership for UI/API: `workspacesOf(user)`: admin sees all live workspaces; others the tenant workspaces that are live; product owners further filtered to workspaces with an assignment. Current workspace = cookie `bauherr-ws` (slug, Max-Age 1y, Lax) else first by name.

**Multi-tenancy:** Payload multiTenantPlugin with `tenantsSlug 'workspaces'`, tenant field name `workspace` (update admin only), applied to every collection except `workspaces`, `bauherren`, `agent_keys`, `instance_state`; admin has all tenants (`userHasAccessToAllTenants`). In practice nearly all server code uses `overrideAccess:true` plus explicit `workspace_id` scoping and `grant*` helpers (2.3). Port: explicit `workspace_id` on every tenant table and a single scoping helper; do not rely on a plugin. Built-in `payload-*` collections are closed to non-bauherr except `payload-preferences`. `/api/[...slug]` exposes Payload REST for every collection under collection access rules (PO test: closed collections answer 403). GraphQL disabled.

### 2.2 Secrets (`secrets.ts`, `collections/seal.ts`)

- `secret(name)`: if `${name}_FILE` set, read file (utf8, trim); else `process.env[name]`; empty/missing throws `missing secret <name>`. Names: `PAYLOAD_SECRET`, `ENCRYPTION_KEY`, `OIDC_CLIENT_SECRET` (compose uses `*_FILE` under `/run/secrets`).
- Encryption: key = `sha256(ENCRYPTION_KEY)` (32 bytes). `encrypt`: random 12-byte IV, AES-256-GCM, no AAD; stored string `"enc:v1:" + base64(iv(12) || tag(16) || ciphertext)`. `decrypt`: strip prefix (6+1 = 7 chars `enc:v1:`), split 12/16/rest, no prefix check. `isEncrypted` = starts with `enc:v1:`. `seal(v)` = encrypt if non-empty string not yet encrypted (idempotent). Write-only fields (never returned): `connections.secret`, `connections.*` webhook secret (second sealed field), `products` incident/alert secret (`incident_secret`), `workspaces.gateway_key` (generated `sk-bauherr-<48 hex>` and encrypted on create when empty). Readers decrypt in `connectionInput`, `core/hooks/store`, `core/alerts/store`, gateway-admin.
- `PAYLOAD_SECRET` is also: HS256 key for `bauherr-session`; HMAC key for request file/picture URL tokens (`core/requests/markdown.ts`); Payload's own JWT and apiKey derivation. Port must migrate the encrypted blobs 1:1 (same `ENCRYPTION_KEY`) via the importer or re-encrypt.
- Agent keys: `bha_` + 32 random bytes hex (68 chars); stored only as `sha256(token)` hex in `agent_keys.key_hash` (unique, hidden) + `prefix` = first 8 chars of the token; shown once.
- Personal API key: `randomBytes(32).hex` written to Payload `apiKey` (Payload encrypts/indexes it itself; exact scheme is Payload-internal: `apiKeyIndex` HMAC of key with PAYLOAD_SECRET). Port: store sha256 only like agent keys; importer can recover plaintext via Payload's decrypt and rehash, or force re-issue (open question).

### 2.3 Key management functions (`api-key.ts`), people helpers

| Function | Behaviour |
|---|---|
| `hasApiKey(payload,id)` | `bauherren.enableAPIKey` |
| `rotateApiKey(payload,user)` | new 64-hex key, `enableAPIKey=true`; returns key. Throws "A signed-in Bauherr is required." if user id empty |
| `revokeApiKey` | `enableAPIKey=false` |
| `mintAgentKey(payload,user,label,workspace)` | refuses archived workspace ("That Workspace is deleted: restore it first."), non-member (`mayWorkIn`, admin passes) ("You are not a member of that Workspace."); label trimmed, empty becomes `agent`; creates row `{owner,workspace,label,keyHash,prefix}`; returns token once |
| `revokeAgentKey(user,keyId)` | row must exist and be owned by user else "No such agent key."; sets `revokedAt=now` (never deleted) |
| `replaceAgentKey` | revoke all unrevoked keys of (owner, workspace, label), then mint (unused) |
| `listAgentKeys(user,workspace)` | rows of owner+workspace, newest first, fields id,label,prefix,lastUsedAt,revokedAt |
| `resolveAgentKey(payload,token)` | by `sha256` hash; null if missing/revoked/owner gone; throws ACCOUNT_LOCKED if owner locked; sets `lastUsedAt=now` on every successful use; returns `{keyId, workspace, owner{...row, collection:'bauherren'}}` |

`agent_keys` access: no create/update/delete via API; read admin all, bauherr own (`owner`), others none.

Request grants (`(app)/lib/conversation-access.ts`, used by routes; replicate exactly):
- `signedIn()`: no person gives 401 `{error:'Sign in first.'}` (`SIGN_IN_FIRST`).
- `mayUse(person, ws)` = not product-owner AND isBauherr AND ws in `workspacesOf(person)`.
- `chosenWorkspace(person, asked)`: `asked` else cookie `bauherr-ws` slug else first workspace.
- `grantWorkspace(asked)`: 401, else 404 (`Response(null,404)`) when no workspace or `!mayUse`.
- `grantConversation(rawId, access='all'|'files')`: id must be int > 0 else 404; conversation workspace null => 404; product-owner with `files`: allowed iff conversation belongs to a record, `requestScope(record)` exists, `mayOpenRequest`, and `findRequestConversation(ws, record) === id`; otherwise `mayUse`. Denial is 404 not 403 (no existence leak).
- `grantNewRequest(asked, product)` / `grantRequest(rawId)`: `mayRequest` = workspace in `workspacesOf(person)` AND `mayOpenRequest(person,{workspace,product})`; draft loaded by conversation id.
- `mayOpenRequest(person, scope)`: product-owner => assignment exists and (scope all-products OR product in list); else isBauherr AND `mayWorkIn(workspace)`.

### 2.4 HTTP routes (all `runtime nodejs`, `force-dynamic`)

Error convention: missing/foreign resource = 404 empty body; unauthenticated JSON routes = 401 `{error:'Sign in first.'}`; refusals with message = `{error}`; Payload REST uses `{errors:[{message}]}`.

| Method + path | Auth | Request | Response |
|---|---|---|---|
| GET `/api/health` | none | none | 200 `{ok:true,version,commit,startedAt}` or 503 `{ok:false,stale:[taskSlug],version,commit,startedAt}`. `version=BAUHERR_VERSION||'dev'`, `commit=BAUHERR_REVISION[0..7]||'unknown'`, `startedAt` = process start ISO. Stale = scheduled tasks overdue (3.5) |
| POST `/api/hooks/[connection]` | forge webhook signature | raw body max `MAX_BODY_BYTES=5*1024*1024` (content-length pre-check + streaming cap) -> 413 empty; id `Number(param)` must be int >=1 else 401 | `receiveDelivery`: webhook row of connection (kind, decrypted secret); no secret or bad signature => 401 (github: `x-hub-signature-256` HMAC; gitlab: `x-gitlab-token`); else mark delivered, reduce event (`x-github-event`/`x-gitlab-event`), enqueue jobs for tracked sources, 202 empty. Detail in forge-mirror spec |
| POST `/api/alerts/[product]` | `Authorization: Bearer <secret>` (sha256 + timingSafeEqual) | JSON, cap `MAX_ALERT_BYTES=256*1024` (header + stream); Grafana/Alertmanager payload or `{title,fingerprint}` | unknown product, setting off, no secret, wrong secret => 404 (indistinguishable); rate limit `allowAlerts(product, now, n)` per minute => 429 + `retry-after: 60` (charged per alert; evaluated before 413/400); body over cap 413; unparsable 400 `{error:'Send Grafana or Alertmanager JSON, or {title, fingerprint}.'}`; forge write failure 502 `{error}`; ok 202 `{opened,commented,ignored}`. Product id must be int > 0 |
| PUT `/api/attachments/upload/[token]` | one-time token (64 hex) | raw bytes, cap `IMAGE_MAX_BYTES=2 MiB` (HTML mockup 1 MiB via type), header `Content-Type` ignored (bytes sniffed: PNG/JPEG/WebP magic, or HTML starting `<!doctype html`/`<html` valid UTF-8) | 201 JSON of `receiveUpload`; errors `UploadRefused(status,msg)`: 404 "Unknown upload address.", 409 used ("This upload address was already used: ask for a new one."), 410 expired ("This upload address expired: ask for a new one."), 409 lease lost ("The run no longer holds its lease: stop working on it."), 413 "The image is larger than 2 MB: shrink it.", 400 "The request has no body: send the file with --data-binary.", plus per-run (12) / per-record (30) image caps and type refusal. `checkUpload` runs before reading the body |
| GET `/api/attachments/[id]` | session | id int>0 | person must be signed in; product-owner => `mayOpenRequest({workspace,product})` of the image; bauherr => workspace of image in `workspacesOf`. else 404. 200 bytes with headers `Content-Type`, `Content-Length`, `X-Content-Type-Options: nosniff`, `Content-Disposition: inline`, `Cache-Control: private, max-age=3600`, and for HTML `Content-Security-Policy: MOCKUP_POLICY` = `sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:` |
| GET `/api/changes?tables=a,b` | session, isBauherr and not product-owner (else 401 `{error:'unauthorized'}`) | tables subset of `CHANGE_TABLES` = records, events, stage_runs, mirror_items, mirror_checks, ticket_sources, connections, agent_sessions; unknown => 400 `{error:'unknown table'}` | `{v, stamps:{table: epochMs|null}}`; stamp = `max(updated_at)` per table scoped to current workspace (cookie), for `ticket_sources` `greatest(max(imported_at),max(facts_at))`; `v` = max stamp (0 if none). No current workspace => `{v:0,stamps:{}}`. Poll endpoint for UI refresh |
| POST `/api/conversations` | session (grantWorkspace) | `{workspace?:number, title: trimmed 1..200, recordId?: int>0}` | 401; 404 if no workspace/foreign; 400 `{error:'Send a title.'}`; recordId given but record not in workspace => 404; 201 `{id}` |
| GET `/api/conversations/[id]` | grantConversation(all) | | `{messages: listMessages}` |
| POST `/api/conversations/[id]` | grantConversation(all) | `{text:string, fileIds:int>0[]=[]}` | 400 `{error:'Send the text and the attached file ids.'}`; transactional `appendMessage(role 'user')`; 201 `{id}`; `UploadRefused` => its status/msg |
| POST `/api/conversations/[id]/files` | grantConversation('files') | raw body cap `FILE_MAX_BYTES=10 MiB` (413 "The file is larger than 10 MB: shrink it."), headers `Content-Type` (declared, sniffed), `X-File-Name` (URI-decoded, cut to 200, default `file`) | allowed types png/jpeg/webp (magic), `application/pdf` (`%PDF-`), `text/plain|markdown|csv` (valid UTF-8, no NUL); empty 400, unknown 415 "Only images (PNG, JPEG, WebP), PDF and text files can be attached."; 201 JSON of `storeFile`. Limits: `MESSAGE_FILES_MAX=10`, `MESSAGE_TEXT_MAX=10000` |
| GET `/api/conversations/[id]/files/[fileId]` | grantConversation('files') | | bytes; headers: nosniff, `Content-Security-Policy: sandbox; default-src 'none'; img-src 'self'`, `Content-Disposition: inline`, `Cache-Control: private, max-age=3600`; 404 if missing |
| POST `/api/requests` | grantNewRequest | `{workspace?, product:int>0}` | invalid body: 401 if signed out else 400 `{error:'Send the product.'}`; product must exist in workspace else 404; in one tx: create conversation titled `New request` and draft `{createdBy: email||'unknown'}`; 201 `{id}` (conversation id) |
| GET `/api/requests/[id]` | grantRequest | | `{messages, draft: draftView}`; 404 if no draft view |
| POST `/api/requests/[id]` | grantRequest | discriminated `{action:'message',text,fileIds[]}` / `{action:'type',type∈TYPES}` / `{action:'send'}` / `{action:'join'}` / `{action:'close'}` | 400 `{error:'Send an action.'}`; handlers: `takeTurn` (LLM), `chooseType`, `sendRequest({reporter: email, role})`, `joinExisting`, `closeRequest`; `role = product-owner iff isProductOwner else bauherr`; `RequestError` => 400, `ModelUnavailable`/`WriteError` => 502 `{error}`; `UploadRefused` => its status; ok => 200 `{messages, draft}` |
| GET `/api/request-files/[id]/[fileId]/[token]` | HMAC token `base64url(HMAC-SHA256(PAYLOAD_SECRET,"request-file:<conv>:<file>"))`, constant-time | | 404 on any mismatch; allowed if draft state `sent` OR conversation has a record; headers as conversation file but `Content-Disposition: inline` only for `image/*` else `attachment`. Used in forge issue bodies |
| GET `/api/request-pictures/[id]/[attachment]/[token]` | HMAC token over (record id, attachment id), key PAYLOAD_SECRET | | 404 unless attachment's record == id; CSP MOCKUP_POLICY for HTML else `sandbox; default-src 'none'; img-src 'self'`; inline; nosniff; private cache 1h |
| GET `/api/fake-forge?repo&number` | none, returns 404 unless `BAUHERR_E2E_FAKE_FORGE=1` | | e2e only: `{calls, issues}` or `{blockedBy,parent}` |
| ANY `/api/[...slug]` (Payload REST) | Payload auth | | REST for all collections incl. `POST /api/bauherren/login`, `/api/bauherren/me|logout|...`; see 6 |
| GET `/auth/oidc/login`, `/auth/oidc/callback` | none | | 2.1 |
| ANY `/mcp` (GET POST DELETE) | Bearer | JSON-RPC | 2.5 |

`proxy.ts` (matcher `/admin`, `/admin/:path*`, `/tickets/:id`): `/tickets/*` with `?tab=` in {`brief`->`stage=brief`, `result`->`stage=verify`, `activity`->drop param} 307 redirect (`legacyTicketUrl`, pure); anything else under matcher (i.e. `/admin*`) redirects 307 to `/settings` unless `BAUHERR_ENABLE_ADMIN=1`. Same guard in admin page and Payload server function.

Product-owner route policy (test `product-owner-guard-routes`): open to PO: hooks, alerts, health, attachments/upload, request-files, request-pictures, `requests POST`, `requests/[id] GET/POST`, oidc login/callback. Every other route must answer a PO 401/403/404 (22 route+method pairs asserted).

### 2.5 MCP server (`app/mcp/route.ts` + `core/run/mcp/*`)

Transport: MCP Streamable HTTP via `WebStandardStreamableHTTPServerTransport`, **stateless** (`sessionIdGenerator: undefined`), `enableJsonResponse: true` (plain JSON, no SSE). A new `Server({name:'bauherr',version:'0.1.0'}, {capabilities:{tools:{}}, instructions?})` per request. `instructions` = `AGENT_INSTRUCTIONS` only for agent keys.

Auth per request: header `Authorization: Bearer <token>` regex `^Bearer\s+(.+)$` i; none => 401. Then:
1. `resolveAgentKey(token)` (locked owner => treated as null, then falls to step 2 where it fails). If found: owner must satisfy `isBauherr(owner) && mayWorkIn(owner, key.workspace)` and workspace not archived, else 401. Context `agent = {deps, workspace, keyId, origin: PUBLIC_URL||'http://localhost:3000'}`.
2. Else Payload `auth` with `bauherren API-Key <token>`; user must exist, collection `bauherren`, not in `lockedRequests`; context `person = {deps, person:{id:String, role:String, workspaceIds: tenantIds}}`. No role check beyond existence (product-owner cannot hold API keys).
Errors: 401 JSON-RPC `{jsonrpc:'2.0',error:{code:-32001,message:'unauthorized'},id:null}` + header `WWW-Authenticate: Bearer`; `refuse(403)` with code -32003 exists but is never called.
`tools/list`: tools whose `access` context exists (`agent` or `person`), each `{name, description, inputSchema: JSONSchema(input) + type:'object'}` (zod 4 `toJSONSchema io:input`). `tools/call`: `callTool(name,args ?? {})`; result returned as `content:[{type:'text', text: JSON.stringify(result)}]`; any throw => `isError:true`, text = zod issues `"path: message; ..."` (`(input)` when path empty) or `error.message`. Unknown tool => `UnknownTool` "There is no tool X: list the tools first.". Wrong key kind => `WrongKeyKind` "X needs an agent key: use the right key." / "X needs the personal API key of a person: use the right key.".
All inputs are `z.strictObject` (unknown fields rejected).
Agent-key tools additionally call `ownRun(context, runId)`: run's record must be in the key's workspace else `RunNotFound` "Run N does not exist: check the id."; lease checks via `authorize(payload, runId, leaseToken)` (kernel spec).

Tools (10; `ROLES=['builder','reviewer','verifier']`, `MAX_CAPACITY=4`):

| Tool | Access | Input | Behaviour / output |
|---|---|---|---|
| `connect` | agent | `{role: enum ROLES, label?: 1..64 trimmed, capacity?: int, clientSession?: /^[A-Za-z0-9_-]{8,64}$/, model?: 1..100, instance?: 1..64}` | `clientSession` required in practice else `ClientSessionMissing` ("Pass clientSession: run printenv CLAUDE_CODE_SESSION_ID ..."). capacity = clamp(asked ?? 1, 1..4). `client_key = "key-<keyId>:<role>[:<instance>]"`. Upsert `agent_sessions` on unique (`workspace_id`,`owner_id`,`client_key`): insert from `agent_keys` row (owner = key owner); on conflict update label, capacity, client_session, model (coalesce new, old), connected_at, last_seen_at, clear disconnected_at/end_reason. Returns `{session: public_id (uuid), role, capacity}` |
| `next_work` | agent | `{session: 1..100}` | tx: update session `last_seen_at` where public_id, workspace, key match and not disconnected (else `SessionNotFound` "Session X is unknown or closed: call connect again."); count live runs (`stage_runs` leased_by=session, status `claimed`, `lease_expires_at > now`); if >= capacity returns `{status:'at_capacity', holding:[runIds], capacity}`; else `claim(... executor:'session', clientSession)`: none => `{status:'idle'}`; else build `contextPack(deps, run)` (on `ModuleMissing` releases the run and rethrows) => `{status:'work', runId, leaseToken, context}` |
| `heartbeat` | agent | `{runId:int>0, leaseToken:1..200, step?: string or {text,kind,planStep?,output?,status?,files?}, criteria?: [{id,status:met|open}]}` | `beat(...)`: extends lease, stores typed step (kinds thinking, read, edit, command, test, error, question, steer, note; output keeps last 4 KB; status running|done|failed) and criteria self-checks; returns `{leaseExpiresAt, referenceData:{newComments}}` (comments since last heartbeat, once) |
| `search` | agent | `{runId, leaseToken, query: 1..200, limit: int 1..20 default 10}` | product of run's record; `{items: searchItems(workspace, product, query, limit), knowledge: knowledge.search(ws, query, limit, productSlug)}` |
| `attach_proof` | agent | `{runId, leaseToken, criterion?, kind: screenshot|recording|output|link|mockup|before|after, sha?, body?<=20000, url?<=2000 (z.url), upload?:{contentType: png|jpeg|webp|text/html, caption 1..200}, screen?<=200, width?: int 200..4000}` (exactly one of body/url/upload; rules in `attach-rules.ts`) | no upload: needs `criterion`+`sha`, criterion must exist on the record, inserts `proofs` row (`source 'session'`), returns `{proofId}`. With upload: `requestUpload` creates a pending `attachments` row (token 32 bytes hex stored as hash, lease hash, TTL `UPLOAD_TTL_MS=10 min`) and returns `{uploadUrl: <origin>/api/attachments/upload/<token>, expiresAt}`; kinds mockup (no criterion/sha), screenshot (criterion+sha, creates proof on upload), before/after (screen must be a Brief mockup screen, width, sha, no criterion). HTML only for mockup |
| `fetch_file` | agent | `{runId, leaseToken, fileId}` | returns `{name, contentType, bytes, base64}` of a comment file on the run's ticket else `FileNotFound` |
| `ask` | agent | `{runId, leaseToken, question 1..200, options: 2..4 strings 1..100, suggestion?}` | refuses options matching regex sets `STAGE_MOVES`, `WAIT_FOR_TICKET`, `FACTORY_ACTIONS` (exact patterns in `core/run/mcp/ask.ts`, port verbatim) with `OptionRefused`; `askOwner(...)` ends the run; returns `{status:'asked'}`; `DecisionError` becomes `OptionRefused` |
| `submit` | agent | `{runId, leaseToken, result: unknown}` | `submit(...)`; returns accepted or problem list (one fix turn) |
| `release` | agent | `{runId, leaseToken, need?: 1..120}` | `releaseRun`; `need` parks ticket; returns `{status:'released'}` |
| `decide` | person | `{record:int>0, ask:1..100, choice:1..100, seq:int>=0, answers?:record<string,string> (1..100 each), criteria?: string[1..20] max 7, note?: <= NOTE_MAX*2}` | `decide(record, person, decision, deps)` (stale card refused); returns `{status:'decided'}` |

`AGENT_INSTRUCTIONS` (quote verbatim in port, `IDLE_PAUSE_MINUTES=1`): see `core/run/mcp/instructions.ts`.
Tests count: mcp-route test says "nine tools", mcp-tools test says "ten tools" (fetch_file added later; 10 is current).

## 3. State machines and invariants

### 3.1 Sessions and credentials
- Cookie session: valid iff signature ok AND `exp` future AND row exists AND `sessionVersion == v` AND not locked. Events that invalidate: UI logout (+1), OIDC role refusal of existing account (+1), TTL (14d), lock.
- Agent key: states `active` -> `revoked` (terminal; `revokedAt` set). `lastUsedAt` written on each authorized MCP call. Archived workspace blocks use (401) and minting; restoring the workspace re-enables existing keys.
- OIDC transaction cookie: valid 600 s, deleted after callback.
- Upload token: pending -> used (content stored) / expired (10 min) / lease-lost; checks order: format (64 hex), row, used (409), expired (410), run `claimed` and lease hash equals (409).

### 3.2 Workspace lifecycle (`workspace-delete.ts`)
States: `live` (archived_at NULL) -> `archived` (archived_at, purge_at = now + `RESTORE_DAYS=14` d) -> `purged` (rows gone) ; `archived` -> `live` via restore while `purge_at > now`.
- `archiveWorkspace(user, ws, now)`: Admin only ("Only an Admin can delete or restore a Workspace."); actor = `user.email` else throws "a human touch needs a named person". In one tx with `pg_advisory_xact_lock(hashtext('workspace-archive'))`: workspace must exist and not be archived ("Workspace not found."), another live workspace must exist ("You cannot delete your last Workspace."); set `archived_at`, `purge_at`, **`gateway_key = NULL`**; end all open `agent_sessions` (`disconnected_at=now`, `end_reason='disconnect'`); insert `human_touches(kind 'workspace:delete', actor, detail {id,slug,name})` (no workspace_id); delete gateway keys (workspace and session) inside the tx if gateway enabled; after commit `renderModels` (errors logged only).
- `restoreWorkspace`: Admin; same advisory lock; must be archived and `purge_at > now` ("This Workspace cannot be restored."); clears both; inserts `human_touches('workspace:restore', workspace_id)`; re-renders models. Keys are NOT restored (gateway_key stays NULL; operator rotates key which regenerates). 
- `purgeWorkspace(ws, now)`: one DB tx + advisory lock; only if `archived_at NOT NULL AND purge_at <= now` else returns false (rollback); `unlinkPeople` (remove workspace from `tenants` and `assignments` of every Bauherr via Payload update); null `human_touches.workspace_id` for `workspace:%` rows; null `workspaces.knowledge_connection_id`; delete in `PURGE_ORDER`: human_touches (non `workspace:%`), repo_instruction_files, ticket_relations, release_notes, product_releases, mirror_checks, mirror_comments, mirror_items, events, proofs, attachments, request_drafts, conversation_files, conversation_messages, conversations, run_model_cost, stage_runs, memory_document_versions, retro_messages, retros, records, agent_sessions, agent_keys, ticket_sources, repositories, products, connections, knowledge_chunks, bauherren_assignments (by `workspace_id`), then `bauherren_tenants` (`tenant_id`), `workspaces` (`id`); cascaded by FK: `bauherren_rels`, `payload_locked_documents_rels`, `learn_events_archive` (`PURGE_CASCADED`, coverage test enforces every workspace-referencing table is in one list); insert `human_touches('workspace:purge', actor 'system')`; commit; then (if gateway) remove provider files `ws-<slug>.*` and re-render. Any error => rollback, rethrow; `purgeDueWorkspaces` swallows per-workspace errors (logged) and retries next run (daily task `0 0 4 * * *`).
- Archived workspaces are invisible: `live` filter `{archivedAt not exists}` in `workspacesOf`, `modelsInUse`, model rendering, MCP auth.
- `deleteImpact(ws)` = counts `{products, sessions (open), connections}` for the confirm dialog.

### 3.3 Gateway integration (agentgateway)
Control plane artifacts:
- Admin HTTP API `GATEWAY_ADMIN_URL` (e.g. `http://gateway:15000`), resource path `/api/config/resources/llm.apiKey`. `call(method,path,body)`: up to 4 attempts, backoff `250*2^i` ms before attempts 1..3 (500, 1000, 2000), `AbortSignal.timeout(GATEWAY_ADMIN_TIMEOUT_MS||10000)`, retries on network error and >=500, stops on <500; error `gateway <METHOD> <path>: <status|network error>`; returns JSON.
- Workspace key (resource name `workspace-<slug>`): `value = {key: decrypt(workspaces.gateway_key), metadata:{name,user: name}, allowedModels:[`ws-<slug>/*`], budgets:[{name:'monthly', limit:{unit: 'Tokens'|'USD', amount}, window:{rolling:'30d'}, onBudgetExceeded:'Block'}]}`; unit tokens iff `budgetUnit=='tokens'` (amount `budgetTokens30d ?? 20_000_000`) else USD (`budgetUsd30d ?? 50`). Upsert: GET list, find by `value.metadata.name`, `PUT .../<id>` or `PUT KEYS {resources:[{value}]}`.
- Session key (name `workspace-<slug>-session`, `metadata.kind 'owner-session'`, `allowedModels ['sub/*','claude-*','ws-<slug>/*']`, budget USD `SESSION_BUDGET_USD` (default 100) rolling 30d, `onBudgetExceeded:'Audit'`). Key value reused unless `rotate`; new key = `sk-bauherr-` + 24 random bytes hex. If `BAUHERR_SESSION_KEY_FILE` set the key is written there (0600; chown to dir owner when running as root).
- `ensureKey(ws)` runs on workspace create and whenever budget fields change (workspace-hooks), plus `rotateKey` (new encrypted gateway_key, then ensure). Fails with "workspace <slug> has no gateway key" when archived/empty. `deleteKey(slug)` removes both resources.
- `gatewayEnabled()` = `GATEWAY_ADMIN_URL` set (logs info when not).
- `budgetStatus(slug)`: 60 s in-memory cache; connects to `GATEWAY_DATABASE_URL` (Postgres of the gateway) `SELECT COALESCE(SUM(cost),0) FROM request_logs WHERE agentgateway_user = 'workspace-<slug>' AND completed_at > now()-30 days`; limit from the workspace key resource budget[0].limit.amount; returns `{spentUsd, limitUsd|null}`.
- `config.yaml` edits (`gateway-config.ts`, file `<GATEWAY_CONFIG_DIR||/gateway>/config.yaml`, serialized by an in-process promise queue `withConfig`; writes tmp file `<path>.<uuid>.tmp` 0600 then rename): `ensureManaged(cfg, catalogFiles, tracing?)` idempotent: (a) tracing set/delete only when arg !== undefined (no caller passes it: dead); (b) add `frontendPolicies.accessLog.database.add` fields `session`=`request.headers["x-bauherr-session"]`, `role`=`request.headers["x-bauherr-role"]`, `client`=`coalesce(request.headers["x-bauherr-client"], request.headers["user-agent"])` (only if absent); (c) upgrade `llm.policies.apiKey.location.expression` from `coalesce(request.headers["x-agw-key"], request.headers["authorization"].stripPrefix("Bearer "))` to `KEY_LOCATION = coalesce(request.headers["x-agw-key"], request.headers["x-api-key"], request.headers["x-goog-api-key"], request.headers["authorization"].stripPrefix("Bearer "))`; (d) models named `sub/*` get `requestHeaders.remove` union of KEY_HEADERS (`x-agw-key`,`x-api-key`,`x-goog-api-key`); (e) add `claude-*` model right after `sub/*` as a deep copy without `transformation` if absent; (f) pin `config.standardAttributes.user` to `KEY_NAME_AS_USER_V17_DEFAULT` (long `coalesce(apiKey["agentgateway.dev/owner"], apiKey.user, apiKey.name, apiKey.owner, jwt.sub, jwt.email, basicAuth.username, source.identity.namespace + "/" + source.identity.serviceAccount, source.subjectCn, null)`) if unset; (g) if catalog files exist (`<dir>/catalogs/*.json` sorted) set `config.modelCatalog = [{file: <dir>/catalogs/<f>}]`. `syncManagedConfig` returns changed boolean and only writes when changed; missing/non-object file => no-op false.
- `renderModels(req)`: loads all `connections` with `kind='llm-provider'` (select slug, config, secret, workspace), live workspaces' slugs; per connection `renderEntry`: needs workspace slug, connection slug, and (unless `auth=='ambient'`) a stored secret; `def = PRESETS[config.provider || 'anthropic']`; inline presets decrypt the secret into the YAML; invalid stored config is logged and skipped (`renderModels: skipped Connection <id>, stored provider config is invalid`). Sort by `<slug>/<conn>` (localeCompare); replace all existing models whose `name` starts with `ws-` and keep others; then `ensureManaged`; atomic write. Entry shape from `providers/shared.ts#entry`: `{name:'ws-<slug>/*', provider, params, ...extra, requestHeaders:{remove:[KEY_HEADERS]}, transformation:{model:'llmRequest.model.stripPrefix("ws-<slug>/")'}}` where `<slug>` passed in is `<workspaceSlug>/<connSlug>` (so the model name is `ws-<ws>/<conn>/*`).
- Provider secret files: `<dir>/providers/ws-<ws>.<conn>.<key|json>` mode 0600, tmp + rename (`writeProvider`); `removeProvider`, `removeWorkspaceProviders` (regex `^[a-z0-9-]+\.(key|json)$` after prefix `ws-<ws>.`). File-auth presets reference `{file: <path>}`; inline presets write the secret into config.yaml only (never a provider file, test providers-auth).
- Presets (key = `config.provider`): anthropic (file, catalog), openai (file, openAI, catalog), gemini (file, catalog), greenpt (file, custom completions `providerOverride greenpt`, baseUrl `https://api.greenpt.ai/v1`, default models cheap `glm-5.3-flash`, standard `glm-5.3`, strong `kimi-k3`, catalog), mistral (file, custom completions override `{metadata:{},thinking:{type:'disabled'}}`, baseUrl `https://api.mistral.ai/v1`, defaults `mistral-small-latest`/`codestral-latest`/`mistral-vibe-cli-latest`, catalog), bedrock (file; requires awsRegion), vertex (file json; vertexProject, vertexRegion; `auth.gcp.credential.file`), foundry (file; azureResource; anthropic provider baseUrl `https://<azureResource>.services.ai.azure.com/anthropic`), anthropic-compatible (file; baseUrl; custom `messages`), openai-compatible (file; baseUrl; custom `completions`), bedrock-iam (inline json `{accessKeyId,secretAccessKey,sessionToken?}`), foundry-entra (inline; azureResource, azureTenant, azureClient; client secret into `auth.azure.explicitConfig.clientSecret`), bedrock-ambient / vertex-ambient / foundry-ambient (no secret; admin only; single-workspace instances). Field validation `invalidFields`: `azureResource ^[a-z0-9-]{1,63}$`, `azureClient` GUID, `azureTenant` GUID or domain; `missingFields(preset,cfg)` = required keys empty. `PRESET_FIELDS`: baseUrl, awsRegion, vertexProject, vertexRegion, azureResource, azureTenant, azureClient. Each Def: `{auth, required, secret:{ext,hint}, catalog:boolean, defaultModels:{cheap,standard,strong}|null, render}`.
- `ANTHROPIC_MODELS` / `DEFAULT_MODEL_BY_TIER`: cheap `claude-haiku-5-5`, standard `claude-sonnet-5-5`, strong `claude-opus-5-5`.
- `tierModels(payload, ws)`: per tier `cheap|standard|strong`: if `workspace.modelByTier[t]` set => `ws-<slug>/<value>`; else uses the first (lowest id) llm-provider Connection of the workspace: `ws-<slug>/<connSlug>/<default model>`; no connection => throws `Workspace <slug> has no LLM provider Connection for tier "<t>"`.
- `verifyProvider(slug, key, model)`: up to 3 attempts, 500 ms apart, `POST ${GATEWAY_URL}/v1/messages` Bearer key, body `{model:'ws-<slug>/<model>', max_tokens:1, messages:[{role:'user',content:'ok'}]}`, 10 s timeout; success `{verifiedAt}` else `{lastError:'HTTP <n>'|'network error'}`.
- `completeCheap` posts the same to `/v1/messages` with cheap tier, `max_tokens 2000`, 60 s: **no callers** (dead).
- `checkGateway(payload, now)`: opens a pg client to `GATEWAY_DATABASE_URL`, `SELECT max(version) FROM _agentgateway_request_log_migrations` (errors ignored => null); readiness GET `GATEWAY_URL` host with port forced `15021` path `/healthz/ready`, 3 s timeout; `up = res.ok`. Message when down: if migration > `KNOWN_REQUEST_LOG_MIGRATION=3`: "The gateway is not running and its database is newer (migration N) than this image knows (3). Never downgrade the gateway image: start the version you ran before, or a newer one."; else "The gateway does not answer. Check `docker compose logs gateway`.". Persists `instance_state['gateway'] = {checkedAt,up,message,migration}`. Task `watch-gateway` every minute.
- `gatewayRequests(query{user,sessions[],runs[],from,to})`: empty sessions and runs => `[]`; SQL on gateway DB `request_logs` selecting `started_at, cost, input_tokens, output_tokens, attributes_json->>'agentgateway.session' AS session, attributes_json->>'run' AS run, gen_ai_request_model AS model, http_status` WHERE `agentgateway_user=$1 AND started_at BETWEEN` AND (session = ANY OR run = ANY) ORDER BY started_at; `failed = (http_status ?? 200) >= 400`. `pruneRequestLogs(days)`: `DELETE FROM request_logs WHERE started_at < now() - make_interval(days => $1)`; `days = BAUHERR_REQUEST_LOG_RETENTION_DAYS || 180`.
- Public URL: `gatewayPublicUrl()` = `GATEWAY_PUBLIC_URL` or `http://127.0.0.1:${GATEWAY_PORT||4000}`, trailing `/` stripped (only used in tests/docs now).

### 3.4 Price catalog (`prices.ts`, `price-catalog.ts`) , task `refresh-prices` cron `0 7 * * * *`
- `refreshPrices(payload,{force,now,fetcher})`: disabled when `BAUHERR_PRICES_REFRESH=0` (returns stored status). Fresh when no error and `now - fetchedAt < 24h`, or error and `now - attemptedAt < 1h`; `force` skips. URL = `BAUHERR_PRICES_URL` or `https://raw.githubusercontent.com/agentgateway/agentgateway/main/catalog/model-catalog.json`; fetch `redirect:'error'`, 30 s timeout, `accept: application/json`, size cap `5_000_000` (content-length and body). Failure messages (stored, not thrown): "`<host>` answered HTTP n", "the catalog is larger than 5 MB", "`<host>` could not be reached", "the answer is not JSON", conversion messages, guard messages.
- `convertCatalog(raw)`: needs `providers` object and `metadata.generatedAt` parseable date ("not a model catalog: ..."). Provider/model names must match `^[A-Za-z0-9][A-Za-z0-9._:/@+-]{0,119}$`. Rates (`input`,`output` required; `cacheRead`,`cacheWrite` optional) are decimal strings `^\d+(\.\d+)?$` with value <= `MAX_RATE=10000`; `cacheWriteDetails` keys only `1h`,`12h`; tiers kept only with valid rates and either a numeric `contextOver` (no serviceTier) or `serviceTier` in standard|flex|priority|reserved; model `name` cut to 120; `deprecated = status=='deprecated'`. Output `Catalog` + flat `ListedModel[]`.
- `refusal(prev,next)` guards: fewer than `MIN_MODELS=300` models; fewer than `MIN_KEPT=0.7 * previous`; any model's input or output price jumped by more than `MAX_FACTOR=10` either way (names first 3, "and more"). On refusal the old prices are kept and an error recorded.
- Success: write `<GATEWAY_CONFIG_DIR>/catalogs/base-costs.json` (tmp + rename, 0644), `syncManagedConfig()` (lists the catalog file in gateway config; failure only warned), set `instance_state['price-models']` = `[{provider,id,name,deprecated}]` and `['prices']` = `PriceStatus{fetchedAt,attemptedAt,source(host),generatedAt,models,error:null,changed:[PriceChange],version:1}`. `changed` = price diffs for models in use (`modelsInUse` from `tierModels` or raw `modelByTier` of live workspaces; `modelName` strips `[..]` suffix and path prefix). `rateOf` prefers first-party provider order `anthropic, openai, gcp.gemini, mistral, xai, deepseek`. Previous catalog read from `base-costs.json`, else `anthropic.json`, else `../../deploy/gateway/catalogs/anthropic.json`.
- `instance_state` upsert: `INSERT ... ON CONFLICT (key) DO UPDATE SET value, updated_at = now()` (value jsonb).

### 3.5 Health, jobs
- `staleTasks(payload, now)`: from `payload_jobs` of the last 2 days grouped by `task_slug`: last `completed_at`, first `created_at`, completed count. For each scheduled task: no rows => stale only if another task with the same cron has `done >= 2` (startup grace); else stale if `now - (last ?? first) > staleAfterMs(cron)`. `staleAfterMs`: cron is 6 fields (sec min hour ...): hour numeric => 26 h; minute numeric => 150 min; `*/N` minute => `max(5 min, N*3 min)`; else 5 min (`STALE_TASK_MS`). Port needs its own job table; replace `payload_jobs` with the new scheduler's heartbeat table.
- Scheduled tasks owned here: `resync-knowledge` (1 min), `watch-gateway` (1 min), `refresh-prices` (hourly, gated by freshness), `purge-workspaces` (daily 04:00), `prune-request-logs` (see jobs spec), `reclaim-jobs`. Cron strings include a seconds field.

### 3.6 Knowledge index (`knowledge.ts`)
- Tables: `knowledge_chunks(workspace_id, source, layer 'workspace'|'product', path, logical, product(slug)|null, heading, text, commit, created_at, updated_at)`. State in `workspaces.knowledgeIndexed` json map: `git` = `<repo>@<commit>`, `gitFailed` = `<repo>|<iso>`, `product:<id>` = `<repo>@<commit>`, `product:<id>:failed` = `<repo>|<iso>`.
- `chunk(text, markdown)`: split by lines keeping `\n`; flush on markdown heading (`^#{1,6}\s+...`, not inside ``` or ~~~ fences) or when adding a line would exceed `CHUNK_CHARS=3200`; chunk `{heading, text}`; blank chunks dropped; document reproducible by concatenation.
- Layers: workspace knowledge repo (`knowledgeRepo` + `knowledgeConnection`): all `*.md`; logical path = path minus leading `workspace/`, or `products/<slug>/<rest>` is layer `product` of that slug with logical `<rest>`. Product docs: repo of the product (first repository by id) via connection of the first ticket source of that product; indexes `README.md` and `docs/**/*.md` only; layer `product`, logical `repo-docs/<path>`, `source = "<repo>#<productId>"`; skipped if repo equals the knowledge repo.
- `resync(ws)`: computes targets; deletes chunks whose `source` is not the knowledge repo or a live target; drops stale `product:*` keys; syncs workspace repo (clears `git`/`gitFailed` keys if repo unset); syncs each product; per source: skip while `now - failedAt < BACKOFF_MS=10 min` for the same repo; skip if indexed marker equals `<repo>@<commit>` (`forge.listFiles(repo)` returns `{commit,paths,truncated}`); else fetch files at that commit (`forge.getFile`) and **replace** the source's chunks in one tx (DELETE then INSERT in batches of 200); on error log, record failure marker and save immediately (old chunks kept). Returns true iff index state saved.
- `search(ws, q, limit=20, productSlug?)`: first call triggers `resync` if `knowledgeIndexed` is null; FTS `to_tsvector('simple', heading||' '||text) @@ websearch_to_tsquery('simple', q)`; visible = layer != product OR product == slug; dedupe by `logical`, preferring product layer over workspace (`NOT EXISTS` higher-rank row); order by `ts_rank DESC, path, id`; returns `Citation{source,path,heading,commit,text}`. Port note: Postgres FTS stays; `simple` config.

### 3.7 Forge access (`adapters.ts`, `connection.ts`)
- `ConnectionInput{id,kind: github|gitlab|llm-provider, config json, secret(decrypted)|null, capabilities}`.
- `webOrigin`: github => `https://github.com`; gitlab => `config.baseUrl` or `https://gitlab.com`, must be https ("the GitLab base URL must be https"), returns origin + path without trailing `/`.
- GitHub App iff `config.appId` and `config.installationId` truthy. App auth: `secret` = private key PEM; token cache keyed `connId:appId:installationId:sha256(secret)`; `appAuth` caches installation token and refreshes within 5 min of expiry (library `@bauherr/adapters`, see adapters spec); optional `config.apiUrl` for GHES. PAT otherwise. GitLab: `gitlabPat(secret)` baseUrl webOrigin. `budgetKey = String(connection.id)` (per-connection rate budget).
- `backendFor` throws `connection <id> has no secret` unless fake forge on. `verifyForge`: App => `listRepositories()` must be non-empty ("the installation can not read any repository; add repositories to the App installation"); else `tickets('').whoami()`. `gitToken` = App installation token or the PAT.
- `forgeConfig(kind, id, field)` validates form input: gitlab => `{baseUrl: webOrigin(...)}`; github `auth=app`: `appId`,`installationId` must be `^\d+$` ("Enter the number shown in GitHub."), secret required unless an existing App connection keeps its key ("Paste the App private key."); `auth!=app` on an existing App connection requires a new token ("Enter a personal access token."); `apiUrl` is preserved from the existing config. Errors shaped `{data:{errors:[{path,message}]}}`.
- Fake: `BAUHERR_E2E_FAKE_FORGE=1` replaces every backend with the seeded in-memory fake (also exposes `/api/fake-forge`); `assertFakeAllowed` throws at import if set while `NODE_ENV=production` unless `BAUHERR_TEST_BUILD=1`. `BAUHERR_E2E_OIDC_INSECURE` allows http issuer under the same condition.

### 3.8 Other lib rules
- `path-sets`: textarea `name: glob, glob` per line; name `^[a-z][a-z0-9-]*$`; duplicate name error "The set X is listed twice."; globs comma separated, no whitespace inside ("Paths of X must be separated by commas and contain no spaces."); format sorts by name (localeCompare), `name: a, b` or `name:` for empty.
- `settings-guards`: `blockedBy(products|connections, id)`: products blocked by `repositories` and `ticket_sources` rows (text `"<n> repositories, <n> ticket sources"`), connections by `ticket_sources`; `assertNoTickets(product)` "This Product has N ticket(s) and cannot be deleted."; `assertInWorkspace(collection, ids, ws)` "Not in this Workspace"; `assertAnotherAdmin`.
- `db-pool`: `DATABASE_POOL_MAX` default 20 (min 1), `DATABASE_POOL_TIMEOUT_MS` default 10000, idle 30000; invalid integer throws at boot `"<NAME> must be a positive integer, got \"x\""` (for `min=0`: "a non-negative").
- `factoryRepo()` = `BAUHERR_FACTORY_REPO || 'getbauherr/bauherr'`.

## 4. Persisted data touched

| Table (Payload slug) | Fields used here | Meaning |
|---|---|---|
| bauherren | id, email, password (Payload hash+salt), role enum, uiPrefs json, assignments[] {workspace, scope workspace|products, products[]}, tenants[] {tenant}, githubLogin text, oidcSubject text (indexed, `iss\|sub`), sessionVersion int default 0, oidcSynced date, enableAPIKey bool, apiKey, apiKeyIndex, loginAttempts, lockUntil, sessions[] (Payload), updatedAt | accounts; PO assignments in `bauherren_assignments` (+products rels), tenants in `bauherren_tenants`, `bauherren_rels` |
| agent_keys | owner->bauherren, workspace->workspaces, label, keyHash unique hidden, prefix, lastUsedAt, revokedAt | agent MCP credentials |
| agent_sessions | workspace_id, public_id uuid, owner_id, agent_key_id, role, label, capacity, client_session, client_key, model, connected_at, last_seen_at, disconnected_at, end_reason, unique(workspace_id, owner_id, client_key) | MCP session registry (kernel spec owns the rest) |
| workspaces | id, name, slug, gatewayKey (enc), budgetUsd30d, budgetUnit usd|tokens, budgetTokens30d, modelByTier {cheap,standard,strong}, knowledgeRepo, knowledgeConnection->connections, knowledgeIndexed json, archivedAt, purgeAt | tenants |
| connections | id, workspace, kind, slug, config json, secret (enc), webhook secret (enc), capabilities json, provider/verification fields (`verifiedAt`, `lastError`) | forge and llm-provider creds |
| ticket_sources | product, connection, repo, imported_at, facts_at, workspace | repo to product mapping |
| products | id, slug, workspace, incident secret (enc) | |
| repositories | product, fullName, workspace | |
| knowledge_chunks | see 3.6 | |
| instance_state | key (unique), value jsonb, updated_at | keys `prices`, `price-models`, `gateway` |
| human_touches | kind, actor, at, detail jsonb, workspace_id nullable | audit of workspace delete/restore/purge |
| payload_jobs | task_slug, created_at, completed_at, processing, updated_at | health reads only |
| gateway DB (separate Postgres, `GATEWAY_DATABASE_URL`) | `request_logs(agentgateway_user, started_at, completed_at, cost, input_tokens, output_tokens, attributes_json, gen_ai_request_model, http_status)`, `_agentgateway_request_log_migrations(version)` | read + prune only; owned by agentgateway |
| conversations, conversation_messages, conversation_files, attachments, proofs, records, request_drafts, stage_runs | read/written by route handlers via core stores | see intake/kernel specs |

## 5. Config (env)

| Var | Default | Use |
|---|---|---|
| DATABASE_URL | none | main Postgres |
| DATABASE_POOL_MAX / DATABASE_POOL_TIMEOUT_MS | 20 / 10000 | pool; idle fixed 30000 |
| PAYLOAD_SECRET(_FILE) | required | session HMAC, URL token HMAC, Payload secret |
| ENCRYPTION_KEY(_FILE) | required | AES key seed |
| PUBLIC_URL | `http://localhost:3000` (OIDC requires it set) | cookies Secure flag, redirect URI, MCP origin, upload URLs |
| TRUSTED_PROXY_HOPS | 1 (min 0) | XFF hop count; 0 disables IP limit |
| LOGIN_IP_MAX_ATTEMPTS | 10 | failures per IP per 60 s |
| OIDC_ISSUER, OIDC_CLIENT_ID, OIDC_CLIENT_SECRET(_FILE), OIDC_DISPLAY_NAME | unset | |
| OIDC_ROLE_CLAIM / OIDC_ADMIN_ROLE / OIDC_PRODUCT_OWNER_ROLE / OIDC_BAUHERR_ROLE / OIDC_WORKSPACE_CLAIM | `realm_access.roles` / `bauherr-admin` / unset / unset / `groups` | |
| BAUHERR_E2E_OIDC_INSECURE, BAUHERR_E2E_FAKE_FORGE, BAUHERR_TEST_BUILD | unset | test-only; forbidden in prod unless test build |
| BAUHERR_ENABLE_ADMIN | unset | `1` enables Payload `/admin` |
| BAUHERR_TEST_SCHEMA_READY | unset | tests: skip schema push |
| LOG_LEVEL | info | |
| BAUHERR_VERSION, BAUHERR_REVISION | `dev`, `unknown` | health |
| GATEWAY_ADMIN_URL | unset (disables gateway management) | admin API |
| GATEWAY_ADMIN_TIMEOUT_MS | 10000 | |
| GATEWAY_URL | none | LLM calls (`/v1/messages`), readiness host |
| GATEWAY_PUBLIC_URL / GATEWAY_PORT | `http://127.0.0.1:4000` | public URL |
| GATEWAY_CONFIG_DIR | `/gateway` | config.yaml, providers/, catalogs/ |
| GATEWAY_DATABASE_URL | none | gateway request_logs |
| SESSION_BUDGET_USD | 100 | owner-session key budget |
| BAUHERR_SESSION_KEY_FILE | unset | write session key to file |
| BAUHERR_PRICES_REFRESH / BAUHERR_PRICES_URL | on / github raw URL | |
| BAUHERR_REQUEST_LOG_RETENTION_DAYS | 180 | |
| BAUHERR_FACTORY_REPO | `getbauherr/bauherr` | |

Constants worth keeping verbatim: cookies `bauherr-session`, `bauherr-oidc`, `bauherr-ws`; `SESSION_TTL_S=1209600`; `IP_WINDOW_MS=60000`; `MAX_LOGIN_WAITERS=5`; advisory lock keys `hashtext('workspace-archive')`, `(144, accountId)` account, `143` ambient presets; token prefix `bha_`; gateway key prefix `sk-bauherr-`; encrypted prefix `enc:v1:`.

## 6. Coupling

Payload-specific (to replace):
- Collections/Local API (`payload.find/findByID/create/update/count`, `overrideAccess`, hidden fields `showHiddenFields`) used throughout lib; replace with sqlx repositories.
- `payload.auth({headers})` and `AuthStrategy`; Payload password hashing (PBKDF2-style salt/hash fields `hash`,`salt` on bauherren), `payload.login`, JWT cookie, `sessions` array, login attempt lockout (`loginAttempts`,`lockUntil`), API key (`enableAPIKey`,`apiKey`,`apiKeyIndex`), REST `/api/bauherren/{login,logout,me,...}`, `payload-preferences`, locked-documents, admin UI + importMap + multi-tenant plugin UI; `payload_jobs` queue + `schedule` + `afterSchedule` hook (queue `poll`); migrations/`push`; `createLocalReq` and tx sessions (`payload.db.sessions[txId].db`).
- Password hashes: importer cannot reuse Payload hash unless the Rust side implements Payload's scheme (pbkdf2, 25000 iterations, sha256, 512-byte key, hex salt) -> decide: implement verify-compat, or require OIDC/reset (open question).
- Next-specific: `next/headers` cookies/headers, `NextResponse`, `proxy.ts`, `redirect/notFound`, server actions as the UI's mutation API, `force-dynamic`. Next `allowedDevOrigins`, `staleTimes`, `serverExternalPackages ['@bauherr/runner','@bauherr/adapters']`, `turbopack.root`, `BAUHERR_TEST_BUILD` env passthrough have no Rust equivalent.
- Node/Bun: `node:crypto` (createHmac, timingSafeEqual, createCipheriv aes-256-gcm, randomBytes, createHash sha256), `node:fs/promises` (0600 writes, chown when uid 0), `fetch` + `AbortSignal.timeout`, `pg.Client` for the gateway DB, `openid-client` v6 (use `openidconnect` or `oauth2`+JWT validation crates in Rust), `yaml` (use `serde_yaml`; must preserve unknown keys and ordering reasonably: round-trip through generic value), `zod` (strict objects; use serde `deny_unknown_fields` + validators), MCP SDK (`rmcp` or hand-rolled JSON-RPC: stateless POST, `initialize`, `tools/list`, `tools/call`, `notifications/*`, JSON response).
- Callers (who uses this area): jobs (`jobs/index.ts` resync/price/gateway/purge/prune), collections hooks (`workspace-hooks` ensureKey/renderModels/removeWorkspaceProviders, `connection-hooks` writeProvider/verifyProvider/renderModels, `connections`/`products`/`workspaces` seal), UI actions/pages (`session.ts`, settings, workspace-handlers, connection-handlers), engine/runner (`jobs/runner/deps` uses backendFor/gitToken/tierModels; `core/forge/*` use connectionInput/backendFor; `core/hooks|alerts/store` use decrypt), insights (`gateway-usage`), MCP tools (`knowledge.search`, `workspace-delete.isArchived`).
- `@bauherr/adapters` (Backend, GithubBackend, GitlabBackend, appAuth, patAuth, gitlabPat, FakeBackend) is another area's spec.

## 7. Reduce candidates

| Item | Evidence | Confidence |
|---|---|---|
| `(payload)` admin UI, `importMap.js`, `layout.tsx`, `BAUHERR_ENABLE_ADMIN`, `/admin` proxy redirect, multi-tenant plugin client components | admin hidden unless env; UI replaces it; spec says Payload removed | high |
| `src/lib/forge.ts` `forgeOf` | `grep forgeOf`: only unrelated local functions; no import of `lib/forge` anywhere | high |
| `completeCheap` (gateway.ts) | single grep hit = definition; no tests | high |
| `rotateSessionKey` | only re-exported; no caller | high |
| `replaceAgentKey` | only definition | high |
| `inLiveWorkspace` | only definition | high |
| `gatewayPublicUrl` | used by test only; compose/docs mention; drop unless UI shows it | medium |
| `ensureManaged` `tracing` argument + `applyTracing` | `syncManagedConfig()` is only called with no args (prices.ts:215) | high |
| `refuse(403)` branch / code -32003 in mcp route | never called with 403 | high |
| Config-file migration shims: `OLD_KEY_LOCATION` upgrade, `addClaudeModel` backfill, `pinUserAttribute`, `stripKeyHeaders` repairs of old configs | legacy compat for configs written by earlier versions; a fresh Rust deploy can generate the full config once (shipping a template) | medium |
| `archivedIds()` information_schema probe for `archived_at` column | tolerates old schema; new schema always has it | high |
| `PURGE_ORDER`/`PURGE_CASCADED` string lists | replace with `ON DELETE CASCADE` FKs from `workspace_id` + one `DELETE FROM workspaces` | medium (keeps audit rows rule) |
| `login-lock.ts` in-process queue (`withLoginLock`, MAX_LOGIN_WAITERS) | exists only because Payload rewrites `sessions` array; with stateless JWT/DB sessions no per-email queue needed; keep only per-IP limiter and optional per-account throttling | high |
| `db-session.ts`, `locks.ts` helper (`lockAmbient`), `db-pool` env wrapper | Payload transaction session plumbing | high |
| `schedule.ts`, `health.ts` `staleTasks` cron parsing from `payload_jobs` | replace with scheduler heartbeat table | medium |
| Duplicated body-capping readers (`readCapped`, hooks `readBounded`, alerts `readText`) | three near-identical stream-cap functions | high (use axum `DefaultBodyLimit`/`Limited`) |
| Duplicated "file response headers" blocks in 4 routes | identical nosniff/CSP/cache headers | high (one helper) |
| `gateway.ts` re-export hub, `person.ts`, `retro-settings.ts` (3 lines) | trivial indirection | high |
| `fake-forge.ts` seeded 210 filler tickets (`RELATION_TITLES`) and `/api/fake-forge` route | e2e fixture; keep only in a test crate/feature | medium |
| `fake-guard` TEST_BUILD gating | replace with cargo feature `e2e-fake` not compiled in release | high |
| GET/DELETE on `/mcp` | stateless JSON server; SDK returns 405/ignores; only POST needed (verify client behaviour) | medium |
| Personal API key for MCP `decide` (person context) | second credential kind; consider folding into agent-key-style tokens with a `scope` column | low |
| `price-models` list + `changed` diffs | only feeds settings UI model dropdown / change banner | low |
| Provider presets `*-ambient`, `bedrock-iam`, `foundry-entra`, `anthropic-compatible`, `openai-compatible` | niche; ambient restricted to single-workspace instances | low (product decision) |
| `capabilities` field of `ConnectionInput` | not read in this area | low |

## 8. Tests the port must keep (apps/server/tests)

Auth and sessions
- [ ] `oidc.test.ts`: claim dot paths; admin > product-owner > bauherr mapping; `OIDC_BAUHERR_ROLE` required semantics (missing claim refused when set); resolveAccount (subject match login, email collision refuse, none create); email_verified === true; ID token claims win over userinfo; session token round trip, 14-day expiry, typ/aud/v checks, wrong key/tamper rejected; strategy accepts valid, rejects stale version/locked/missing; expired lock accepted; http issuer only with insecure flag outside production.
- [ ] `oidc-callback.test.ts`: required-role refusal creates no account; existing account losing role refused and sessionVersion bumped; product-owner role signing in with no assignment; PO never raised by resync.
- [ ] `account-lock.test.ts`: locked account refused for agent key, API key, local JWT, cookie; cookie user wins over locked API key header; failed lock read treated as locked.
- [ ] `login-limits.test.ts`, `login-rest.test.ts`, `login-sessions.test.ts`: defaults 10 / 1 hop; XFF hop selection (1 hop last entry, 2 hops second from right, 0 off, too few entries share `ip:unverified`, warn at most every 10 min); wrong password 401 with Payload message; 6 parallel sign-ins give >=1 429 generic message and none hangs; successes do not count toward IP limit; GraphQL absent; parallel sign-ins keep both sessions; more parallel sign-ins than pool size do not deadlock; account edit during sign-in not reverted.
- [ ] `api-key.test.ts`: rotate changes key only for own row, revoke disables; missing Bauherr refused.
- [ ] `people.test.ts`: rank/roles; assignments (empty products grants nothing); PO claim mapping and never-raised resync; first account becomes Admin; tenants mirror assignments; refuse foreign-workspace product and two assignments per workspace; deleting a product trims assignments.
- [ ] `product-owner-guard-routes/collections/actions/pages.test.ts` + `helpers/guard-lists.ts`: exact open-to-PO lists (2.4, section 3) and everything else refused; `product-admin-fields.test.ts`; `request-new-guard.test.ts`; `requests-bauherr-access.test.ts`; `isolation.test.ts` (workspace A cannot read B).
Routes
- [ ] `attachments-routes.test.ts`: image types stored, screenshot creates proof; non-image bytes refused regardless of declared type; oversize refused by header and by count, nothing stored; unknown/malformed/used/expired token; lease lost; 13th image of run refused; HTML mockup sandbox CSP, 1 MB cap, only kind mockup; GET headers hardened, 404 for other workspace/PO/visitor/pending.
- [ ] `conversations.test.ts`: messages and files stored; 10 MB PNG ok, 11 MB and .exe refused with message; private (401 signed out, 404 other workspace/PO); PO may read/write files only of own request.
- [ ] `changes-route.test.ts`: visitor and PO refused; stamps scoped to workspace; table subset; unknown table 400; admin ok.
- [ ] `health-route.test.ts`, `stale-jobs.test.ts`: version/commit (7 chars)/startedAt; dev/unknown; 503 carries version; allowed gap follows schedule; startup grace.
- [ ] `core/hooks-route.test.ts`, `core/hooks-verify.test.ts`: 401 wrong/missing signature or secret; 413 over 5 MB; 202 untracked; job de-dup per item; head-sha status fan-out; secret stored encrypted.
- [ ] `core/alerts.test.ts`: 404 for off/unknown/no-secret/wrong secret; body cap while streaming; 429 per-minute, charged per alert; storm cap; fingerprint dedupe; resolved alerts; Grafana/Alertmanager payload mapping; mention/closing-keyword neutralising.
MCP
- [ ] `core/mcp-route.test.ts`: auth matrix; agent vs personal tool lists; archived workspace refused; owner left workspace gives 401; tool errors as `isError`; instructions only for agent keys.
- [ ] `core/mcp-tools.test.ts`, `mcp-run-tools.test.ts`, `mcp-ask-options.test.ts`, `mcp-instructions.test.ts`, `mcp-typed-steps.test.ts`, `attach-tool.test.ts`, `leases.test.ts`, `runner-access.test.ts`: ten tools, strict inputs, session/capacity semantics (1..4, per-instance sessions, at_capacity), workspace and lease isolation, option refusals, proof forms, image caps (12/run, 30/record).
Secrets and gateway
- [ ] `providers*.test.ts` (providers, -auth, -db, -multi, -security), `gateway-config.test.ts`, `gateway-select.test.ts`, `gateway-public-url.test.ts`, `prices.test.ts`: every preset renders valid config; inline secrets only in 0600 config.yaml; admin timeout; `ensureManaged` upgrade/idempotency/user expression kept; corrupt secret skipped; azure field validation; ambient/inline presets admin-only and single-instance; stale `.tmp` replaced; slug rules; price guards (300, 70%, 10x), atomic write, 5 MB cap, refresh switch.
- [ ] `github-app.test.ts`, `forge-urls.test.ts`, `fake-guard.test.ts`, `settings.test.ts`: App token reuse and 5 min refresh, verification messages, App fields validation, `webOrigin`, backend per kind, fakes refused in production, settings guards (last admin, foreign workspace, encrypted App key never returned, product delete blocked).
- [ ] `workspace-delete.test.ts`, `workspace-delete-purge.test.ts`, `workspace-delete-purge-coverage.test.ts`: archive Admin-only, not last, stops sessions immediately, hidden from `workspacesOf`; restore before `purgeAt`, keys not restored; purge only when due, whole rollback on error, people and audit rows stay; every workspace-referencing table covered.
- [ ] `knowledge.test.ts`: chunking (headings, fences, oversize), search ranking/isolation/product layer, resync idempotency, back-off, repo switch drops chunks, shared repos.
- [ ] `db-pool.test.ts`: defaults, invalid values throw, exhausted pool fails within 1 s.
- Also e2e (repo `e2e/`, see tests spec) drive login/OIDC against the fake provider.

## 9. Gotchas and open questions

1. Authorization is mostly hand-rolled (`overrideAccess:true` + `grant*`), with Payload collection access as a second layer only for REST/admin. Port must make the grant helpers the single enforcement point and return 404 (not 403) for foreign resources.
2. Two parallel session mechanisms: HS256 `bauherr-session` (OIDC) and Payload JWT `payload-token` (password). Port should unify into one cookie format; docs claim "14 days for both". Decide the new session store (stateless signed cookie with `sessionVersion`, as today, is sufficient).
3. Password hash compatibility with Payload (see 6) and personal API key import (plaintext recoverable only through Payload's reversible encryption + PAYLOAD_SECRET). Choose: verify-compat + rehash on login, forced reset, or OIDC only.
4. `PAYLOAD_SECRET` rotation invalidates sessions and all public request-file/picture URLs already posted into forge issues; the port must keep the same HMAC input strings (`request-file:<c>:<f>`; picture token format in `core/requests/markdown.ts#pictureToken`) and key to keep old links valid. Keep `ENCRYPTION_KEY` and the `enc:v1:` format so imported ciphertexts decrypt.
5. Login queue exists for a Payload quirk; do not reproduce unless sessions are stored in an array column. IP limiter is per process; a new design may use a shared table/Redis-less approach (DB) if more than one replica.
6. `archiveWorkspace` nulls `gateway_key` and restore does not restore it; keys must be rotated after restore (via `rotateKey`). Preserve or fix deliberately.
7. gateway `config.yaml` is shared mutable state with an external process: single in-process queue + atomic rename; port must keep atomic writes and never drop unknown keys; run only one server instance writing it.
8. Gateway spend and logs are read directly from the gateway's Postgres (`request_logs` columns are agentgateway's schema, `KNOWN_REQUEST_LOG_MIGRATION=3`); keep the migration guard.
9. MCP: stateless JSON responses; confirm client compatibility (Claude Code) before dropping GET (SSE) and DELETE (session end). `initialize` must advertise `tools` capability and `instructions` for agent keys. Person tokens and agent tokens share the same Bearer slot, resolved agent-first.
10. Payload REST `/api/*` is still the de facto API for the React components (collections CRUD with access rules) in addition to server actions; the ui-pages-actions spec must enumerate which collection REST calls the SPA needs, otherwise the Rust API needs generic CRUD with the same access matrix (test lists in `helpers/guard-lists.ts`).
11. Time handling: cookies and tokens use epoch seconds (`exp`) vs milliseconds elsewhere; keep types explicit.
12. `knowledge.search` triggers a synchronous `resync` on first use (network calls inside a request); consider moving to the existing 1-minute task only.
13. Alert/hook endpoints answer 404 on auth failure by design (no oracle) except hooks (401). Keep per endpoint.
14. Product decision needed: keep ambient/IAM/Entra provider presets, and keep the `price-models` UI list.
