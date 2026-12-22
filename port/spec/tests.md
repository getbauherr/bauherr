# Spec: tests (apps/server/tests, apps/server/e2e)

## 1. Purpose and inventory

Purpose: pin factory behaviour (lifecycle engine, forge mirror, MCP, runner, views, access guards) via bun:test on a real Postgres, plus Playwright e2e against a running server.
The port keeps the behaviour pins, drops the TS-source/lint-shaped tests, and re-expresses the DB-heavy ones as Rust integration tests with far less harness.

| Path | Files | Lines | Role |
|---|---|---|---|
| tests/*.test.ts | 95 (+1 `gateway-validate.integration.ts`) | ~8.4k | cross-cutting: auth, routes, settings, migrations, gateway/providers, structural |
| tests/core/*.test.ts | 168 | ~17k | engine, mirror, MCP, runner, views, insights |
| tests/core/*.ts (non-test) | 25 | ~2.9k | harnesses/scenarios/fixtures (see 1a) |
| tests/ui/*.test.ts | 28 + `happy-dom-preload.ts` | ~2.4k | React component tests (happy-dom) |
| tests/helpers/*.ts | 19 | 1006 | DB templating, stubs, guard lists, comment scanner, gateway config builder |
| tests/fixtures | 2 json | - | Playwright report samples for e2e-flakes |
| tests/bun-preload.ts | 1 | 26 | preload (see 3) |
| scripts/test.ts | 1 | 24 | runner (see 3) |
| e2e/*.spec.ts | 50 | ~4.7k incl. support | Playwright specs (section 8b) |
| e2e/*.ts support | conversation-page, confirm, sort, retro-targets, user, fake-oidc, inbox | ~250 | page helpers, fake OIDC IdP |
| scripts/seed-*.ts | 17 | - | e2e DB seeders (one per spec group), `seed-e2e.ts`, `seed-bulk.ts` (2,806 tickets) |
| playwright.config.ts | 1 | 56 | projects/gating (see 5) |

Counts: ~1800 `it/test` bodies (tests/ 398, tests/core 1260, tests/ui 143) + ~160 e2e tests. 126-134 of the 268 test files boot a Payload+Postgres DB; 57 core files are pure (no DB).

1a. Core support files (tests/core): `db.ts` (openCoreDb), `harness.ts` (Engine), `scenario.ts` (230), `ticket-scenario.ts` (316), `modules-harness.ts` (197), `runner-harness.ts` (197), `mirror-harness.ts` (136), `release-harness.ts` (137), `mcp-harness.ts` (88), `intake-harness.ts`, `relations-harness.ts`, `views-harness.ts`, `fixtures.ts` (143), `figures-seed.ts`, `grill-scenario.ts`, `mockup-scenario.ts`, `relations-scenario.ts`, `run-seed.ts`, `images.ts`, `git-http.ts` (git http-backend CGI server), `pool.ts`, `question-fixtures.ts`, `question-text.ts`, `ref-text.ts`, `verify-rounds-fixtures.ts`.

## 2. Public surface (test harness API other tests use)

| Symbol | Behaviour |
|---|---|
| `createTestDb(suite, base?, {blank})` | DROP+CREATE `bauherr_test_<suite>_<suffix>` `TEMPLATE bauherr_test_template_<runTag>` (blank = empty DB for migration tests); sets `BAUHERR_TEST_SCHEMA_READY=1` when templated. Returns `{url, drop}`. Name max 63 chars. |
| `ensureTemplateDb()` | pg advisory lock 1012; if template missing: prune stale DBs, spawn `build-template-db.ts` (boots Payload with `push` schema once, destroys, terminates backends). |
| `dropRunTestDbs(runTag)`, `pruneStaleTestDbs(isAlive)` | cleanup: tagged DB `_<pid>_<4hex>` stale if pid dead and not own tag; untagged stale if no connections and `PG_VERSION` mtime > 6 hours (needs `pg_stat_file` privilege). |
| `dbSuffix/testDbName/templateDbName` | suffix = `BAUHERR_TEST_DB_SUFFIX` else (CI ? '' : sha1(repoRoot)[0..6]). |
| `openCoreDb(suite)` -> `CoreDb` | boots Payload on a fresh DB; creates workspaces `alpha`,`beta`, product `p`; applies `LIVE_RUN_INDEX` (partial unique index from migration `20261119_140000_stage_runs`); `fresh(ws?)` creates a record (`createRecord`, source acme/app#1000+n, type bug). |
| `openEngine(suite, modules=TEST_MODULES)` -> `Engine` | engine deps with injected clock `2026-11-19T10:00:00Z`, injected `merge` (records PR numbers, returns `sha-<pr>`), `configFor`, stub modules (intake/brief/build/review/verify with zod result schemas), `work(recordId, role, result)` = claim + submit (auto-submits reviewer before verifier), `view`, `checks(recordId, passed)` appends `checks.finished` + advance, `drain()` releases all queued/claimed runs, `owner` = `{id:'u7', role:'bauherr'}`. |
| `fixtures.ts` | `source` (github acme/app#7 jo), `criterion(n)`, `decision(n)`, `briefed()`, `SAMPLES` (one valid payload per EventType, ~48 types, doubles as events.test completeness check), `ev(type,data)`, `CONFIG` (caps verifyRounds 2, reporterRounds 2, failedRuns 2; riskAreas ['security']; deployWaitMinutes 60), event-prefix lists `inBrief/briefWritten/inBuild/inVerify/inShip/merged`. |
| `mirrorHarness(suite)` | `FakeBackend` (packages/adapters) as forge, clock START `2026-11-19T10:00:00Z`, `HOUR`, seeds ticket_sources/connections, drives `syncSources`; `readerOf`, `withTickets` (override reader methods). |
| `flowHarness`/`runner-harness` | full flow with real git: `makeRemote()` = bare repo + `file://` URL, `pushOther(branch)`; runs `workNext` with fake `AgentOutcome` and `RepoAccess`. |
| `releaseHarness` | `recording(backend)` Proxy records which forge methods were called; staging/production workflow YAML fixtures; NOW `2026-11-25T12:00:00Z`. |
| `openMcp(suite)` | two members alpha/beta (bauherren users + agent key via `mintAgentKey`, personal key via `rotateApiKey`), `call(name, raw, contexts)` = `callTool` registry, `claimed(member, role, capacity)`. |
| `setupGuard(suite)` (product-owner-guard.ts) | boots DB, creates PO + bauherr users, real sign-in cookies, `nextHeadersMock` (mock.module of `next/headers`), `partition(what, all, po, bauherr)` = exhaustive-list assertion. |
| `guard-lists.ts` | hand-maintained lists: `PO_PAGES`(5), `BAUHERR_PAGES`(~25), `PO_ROUTES`(11), `BAUHERR_ROUTES`(11), `PO_ACTIONS`(6), `BAUHERR_ACTIONS`(~70); tests assert every Next page/route/server-action/collection is in exactly one list. |
| `bootBlankPayload/forPayload/insertProduct/insertConnection/insertSource/runSql` | migration tests: blank DB, run migrations `[0..i)`, seed rows by raw SQL, run migration `i`, assert. |
| `stubEnv/stubGlobal/unstub*`, `fetchStub`, `stubPayload`, `cookiesMock`, `localReq`, `queryRows`, `personOf/bauherrOf` | vitest-style stubs for bun:test, typed helpers. |
| `buildConfig(dir)` (gateway-config.ts) | renders `deploy/gateway/config.yaml.tmpl` + one model per PRESET to a temp dir; `AGW_IMAGE` from compose.yaml. |
| `scanComments/bannedComments`, `scanForbidden` | TypeScript-AST comment scanner, forbidden-names scan (`BAUHERR_FORBIDDEN_NAMES`). Structural, see 7. |

DB/network touched by tests: Postgres (admin DB `postgres` for create/drop; default `postgres://bauherr:bauherr@127.0.0.1:54330/bauherr`), local `git` (init/clone/push, `git http-backend` CGI), no real forge/LLM (FakeBackend, injected agent/model fns, `fetchStub`).

## 3. Harness mechanics, state machine, invariants

3a. Run flow (`bun scripts/test.ts`):
1. runTag = `<pid>_<4hex>`; env `BAUHERR_TEST_TEMPLATE_DB=bauherr_test_template_<tag>`, `BAUHERR_TEST_DB_SUFFIX=<tag>`.
2. Run 1: `bun test --parallel --path-ignore-patterns tests/ui/**`. Run 2: `bun test --parallel --preload ./tests/ui/happy-dom-preload.ts tests/ui`.
3. `dropRunTestDbs(tag)`; exit 0 only if both exit 0.
4. `bun-preload.ts`: throws unless `BUN_TEST_WORKER_ID` set (reason: `mock.module()` leaks across files without `--parallel`); defaults `PAYLOAD_SECRET=test-secret`, `ENCRYPTION_KEY=test-key`; `setDefaultTimeout(120_000)`; `ensureTemplateDb()` skipped for tests/ui; swallows ECONNREFUSED (no DB = DB tests fail themselves).
5. `mock-isolation-a/b.test.ts` pin that the parallel-process isolation holds (b sees real module after a mocked it).

3b. Isolation model: one DB per test file (suite name), cloned from a template (schema built once per run via Payload push) in ~100 ms; files run in parallel worker processes; each file `beforeAll` open, `afterAll` drop; tests inside a file share the DB and use `drain()`/`fresh()` for independence. Time is injected (`clock.now`, `now` arg), never `Date.now()` in domain code under test. `DATABASE_URL` mutated via `process.env` per file (global state -> why one process per file).

3c. Invariants pinned by harness-adjacent tests: `no-hardcoded-test-db` (only `helpers/test-db.ts` names/creates test DBs); `test-db-prune` (dead-pid DBs dropped, live and untagged-fresh and non-`bauherr_test_` DBs kept); `db-pool` (defaults max 20, timeout 10 s, idle 30 s; env `DATABASE_POOL_MAX`, `DATABASE_POOL_TIMEOUT_MS`; invalid value throws at boot; exhausted pool rejects next connect within 1 s).

## 4. Persisted data touched by tests (via raw SQL or Payload local API)

Seeded directly in tests (these tables/columns are the ones the port schema must keep compatible with test fixtures): `workspaces`, `products(name,slug,state,workspace_id)`, `connections(name,kind,workspace_id)`, `ticket_sources(repo,product_id,connection_id,workspace_id)`, `records(workspace_id,product_id,source_forge,source_repo,source_number,stage,waiting_on,rank,version,data jsonb)`, `events(workspace_id,record_id,type,actor,data)`, `stage_runs(record_id,status,role,...)` with `LIVE_RUN_INDEX` unique-live-run index, `agent_sessions(workspace_id,public_id,role,connected_at,last_seen_at)`, `mirror_items(~23 cols incl labels/assignees/closes jsonb, head_sha, author_trusted, synced_at)`, `bauherren` (users: email,password,role,tenants), `statements`, `learn_events_archive`, `repo_instruction_files`, `agent_keys`, `payload_jobs`, `ai/request logs` (retention 180 days), `releases/notes` tables. Not exhaustive; full list = `schema-parity.test` SQL over information_schema.

## 5. Config (env vars) read by tests/harness

`DATABASE_URL` (default above), `BAUHERR_TEST_DB_SUFFIX`, `BAUHERR_TEST_TEMPLATE_DB`, `BAUHERR_TEST_SCHEMA_READY`, `BUN_TEST_WORKER_ID`, `CI`, `PAYLOAD_SECRET`, `ENCRYPTION_KEY`, `GATEWAY_ADMIN_URL` (deleted so no gateway calls), `GATEWAY_PORT`, `GATEWAY_PUBLIC_URL`, `GATEWAY_UI_URL`, `MEDIA_DIR`, `BAUHERR_FORBIDDEN_NAMES`, `BAUHERR_PRICES_REFRESH`, `BAUHERR_REQUEST_LOG_RETENTION_DAYS`, `BAUHERR_EVAL_GATEWAY_URL/KEY/MODEL`.
e2e: `BASE_URL` (default http://localhost:3000), `E2E_EMAIL`, `E2E_PASSWORD_FILE`, `E2E_FAKE_FORGE`, `E2E_ADMIN_ENABLED`, `E2E_OIDC`, `E2E_WORKERS` (1), `E2E_RETRIES` (0), `TEST_PARALLEL_INDEX` (worker user email gets `-w<i>`), `FAKE_OIDC_PORT` (4010), `FAKE_OIDC_SUB` (po-oidc), `OIDC_CLIENT_SECRET`.
Playwright gating: spec needs login unless credentials set (19 specs in `signInSpecs`); tags `@fake-forge`, `@oidc`, `@admin-enabled/@admin-disabled` filtered with grepInvert; three projects serial by dependency: `parallel` -> `forge-calls` (repo-files, requests-page: count forge calls) -> `forge-writes` (ticket-relations). `perf.spec` (fake forge) vs `perf-load.spec` mutually exclusive. expect timeout 15 s; screenshot on.

## 6. Coupling

Replaced by port: Payload (`getPayload`, `payload.create/find/auth`, `payload.db.drizzle`, collections access control), `payload.config`, migrations registry `src/migrations`, Next.js (`next/headers` mock, server actions, page renders, `NEXT_NOT_FOUND`), Bun (`bun:test`, `mock.module`, `Bun.spawn`), `pg` admin client, happy-dom, `@bauherr/adapters` FakeBackend (port as Rust fake), `typescript` compiler API (comment scanner), `yaml`, `zod` (row parsing in tests).
Callers: tests import from nearly every `src/core/*`, `src/lib/*`, `src/jobs/*`, `src/app/(app)/**` module; no src module imports tests.

## 7. Reduce candidates

Structural / lint-like (assert on source text or file layout; meaningless after port; delete, replace with clippy/CI):

| Test | What it asserts | Confidence |
|---|---|---|
| no-comments, helpers/comments.ts | AST scan: no code comments outside allowlist | high (clippy/rustfmt + review; or one `grep` in CI) |
| lint-rules, lint-suppression-ceiling, lint-ui-rules | eslint.config messages, suppression count ceiling, raw `<button>` / Radix import ban | high (ESLint stays only for SPA; keep lint-ui-rules only if ESLint kept) |
| state-guards | regex: no `payload.update/delete({where})` in src | high (sqlx only; atomic conditional UPDATE is by construction) |
| forge-write-imports, render-no-forge | no file outside core/forge names a backend constructor; no page/layout calls forge | high -> Rust module visibility (`pub(crate)`) enforces |
| ticket-ref-structure | no `#N` link built outside shared components | medium (SPA only) |
| repo-files | markdown only at listed places, AGENTS.md <= 60 lines, pack/ file <= 100 lines, no "generated" tracked file, strict tsc include list, docs/references.md paths exist, bun.lock only lockfile | medium: keep docs-size and "enforced-by paths exist" as one CI script; drop tsc/bun parts |
| e2e-conventions | grep e2e: no `E2E_EMAIL` in specs, no `page.request` to /api, no `waitForTimeout` | medium (keep as ESLint rule or grep in CI while Playwright stays) |
| e2e-flakes (+fixtures/pw-report-*.json) | tests a Playwright-report flake summariser script | medium (keep only if script survives) |
| design-md, design-contrast, docs-style, docs-bare-tags, registry-lock, seed-test-data, no-learn, no-statements-table, forbidden-names | doc/token/registry/seed text checks, removed-feature greps | high for no-learn/no-statements-table (dead-feature greps; port has no such code), medium for rest (non-Rust CI scripts, or drop) |
| fake-guard (`fakeAllowed`, production marker) | fakes cannot load in production | low: keep the behavioural rule as a Rust unit test (cargo feature `fakes` off in release) |
| migrations-* (8 files, ~1 test each), schema-parity, migrations-registry, task-slug-migration, gateway-select, migrations-history | pin historic Payload migrations (drop-came-back, drop-statements, product-owner, reset-sync-position, someday-label, statement-memory/scope, history) and Payload push == migration schema | high: new hand-written schema + one import migration; replace with 1 test "import rehearsal on prod-copy dump yields expected row counts" |
| mock-isolation-a/b, bun-preload guard, build-template-db | bun `mock.module` leakage | high (no module mocking in Rust) |
| product-owner-guard-* (4 files + guard-lists.ts 202 + product-owner-guard.ts 134) | exhaustive lists of pages/routes/actions/collections per role | medium: keep intent, re-implement as one table-driven route-matrix test over the axum router (iterate routes registered, assert unlisted routes refuse PO); delete lists for Server Actions/collections |
| intake-eval | eval harness unit (12 cases, pass at 10/12) | low: keep only if eval script ported |
| ui/chat-surfaces, ui/sonner-action, ui/connect-help, tests/ticket-words, factory-lib | assert source/DOM strings of React | medium (SPA keeps them; port neither) |

Duplicate/overlapping: `deploy.test` (pure) vs `deploy-flow.test` (DB); `adopted-path` (pure) vs `adopted-flow` (DB); `back-to-brief` vs `back-to-brief-flow`; `verify-gate` (35 tests, pure) vs `verify-gate-flow`; `mirror-*` 12 files share mirror-harness; `providers*` 5 files (+ gateway-config) ~ one gateway-config renderer; `intake-*` 8 files; `migrations-*` 8 files. Rule: keep the pure table test, keep ONE DB flow test per flow for wiring. Estimated cut: ~40% of tests/ (migrations, structural, Payload-collections, Next guard lists, login-sessions Payload deadlock tests ~ 800 lines) are dropped outright.
Pure-function tests with many micro-cases (fold 29, verify-gate 35, react 32, oidc 27, readiness-checks 26, store 26) are the best value per line: port as table-driven `#[rstest]`/array loops.

## 8. Tests covering this area and behaviours to keep

8a. Unit/integration table (approximate; counts = `it/test` bodies)

| Area | Files | Tests | Pinned behaviour (checklist for port) | DB? |
|---|---|---|---|---|
| Engine pure: fold, decide table, gate, verify-gate, fewer-rounds, pull-conflict, back-to-brief, adopted-path, deploy, react, status, events, schema, replay, record-diff, auto-accept-rules, reporter-due, readiness-checks, release-version, views-status/reorder/timeline/activity, time-split, insights-outliers, card-meta, run-health, failure-facts, next-* | ~60 | ~550 | event fold determinism (never throws on any ordering), `SAMPLES` has one valid payload per event type, decide matrix "exactly the specified rows", stale decision refused, verify gate refusals (author cannot verify own patch, stale patch id, head moved, met-on-test while checks red, pass with open finding), rounds caps (verifyRounds 2, reporterRounds 2, failedRuns 2), reporter reminder at 7 days once per round and silence at 21 days, auto-accept conditions (threshold inclusive), semver proposal rules, rank renumbering (no half gap), time-split four parts | no |
| Engine flows (DB) | ~45 | ~300 | happy path to done w/o gate; Brief card on open decision; merge via injected merge records sha; refused merge -> failed ship run + question; send-back loops; adopted PR flow never builds; back-to-brief ends live run, refuses its calls; archive/restore; stop/restart run; closed record releases runs; blocked-by waits then auto-starts; pacing (5 backlog Briefs, sixth parked, resume lowest rank); parked-need; epic parts; stacked ship; deploy wait/stall/check-again; drop-criteria; open-feedback; release run idempotent steps (tag, draft, deploy, check, publish, mark); requests intake rounds; retro; refine (Brief Q&A with model) | yes |
| Leases/concurrency | 3 | ~22 | enqueue idempotent per (record,stage,fingerprint); second live run with other fingerprint = `RunConflict`; claim lowest rank then oldest; heartbeat extends lease (`LEASE_MS`), wrong token = `WrongLeaseToken`; exactly one of two concurrent identical decisions wins (`StaleDecision`), exactly one of two concurrent submits | yes |
| Mirror/forge | ~25 | ~170 | sync pages 50 items/run, idempotent upsert, gone-marking, cursor not moved back for late index, error keeps cursor and does not stop healthy source, rate-limit pause/resume, 5xx hold 2 min, poll every 5 min below 20 % remaining, forge writes (stage label swap keeps person labels, AI disclosure line first once, status comment edited in place, no write for observing Product, held effects replayed after outage), webhooks (401 bad signature, 413 > 5 MB, 202 untracked repo, GitHub HMAC / GitLab token), intake-select/enter/adopt/someday/backlog/external-held, conflict detection, checks -> `checks.finished`, search (web-style query syntax) | yes (+ pure map/select) |
| MCP | ~6 | ~45 | ten tools, unknown fields refused, agent key cannot decide and personal key cannot use agent tools, cross-workspace refusal, archived-workspace key refused, invalid result gets exactly one fix turn, attach_proof body xor url, mockup rules, session capacity, typed steps stored | yes |
| Runner job (git) | ~15 | ~100 | PR opened with pr/headSha/patchId from checkout, description from record under disclosure, agent changes committed never work folder, context pack files, token never in stored error, forge outage releases (not fails) run, comments written in turn handed to next turn, command proofs (exit code + output stored), pool limit | yes (+ real git) |
| Views/insights/board SQL | ~17 | ~108 | board columns per stage order, filter by product/workspace, scoped lanes + cursor paging with exact totals, rank ordering, held issues, insights figures vs hand count, range resolution (since last release), model cost table, no-session hold line | yes |
| Access / auth | ~27 | ~160 | login rate limits (10/IP, trusted proxy hops, 429 generic), parallel sign-in keeps sessions, lock after failures, OIDC claim/role mapping (27), product-owner never raised by IdP, first account Admin, last Admin protected, workspace archive/restore/purge (due date, rollback on error, other ws untouched), per-product settings validation (bounds, de-dup, non-admin ignored), key rotate/revoke, PO page/route/action/collection matrix (404 for outside product), workspace isolation | yes |
| HTTP routes | ~16 | ~107 | image upload tokens (one-time, 12 images/run, size caps, magic bytes not declared type, lease still held), mockup 1 MB sandboxed with no network, hardened headers, `/api/health` version + 7-char revision + 503 carries version, `/api/changes` stamps, conversations attachments (10 MB ok, 11 MB / .exe refused), knowledge index (split at headings, rank, re-index on commit change, backoff), version string rules, deploy/wait-health scripts | mostly |
| Gateway/providers/prices | ~8 | ~35 | config.yaml rendered per preset, secrets inline only in 0600 file, slug rules, budget unit tokens vs USD, corrupt secret skipped, ambient/inline presets admin-only, atomic write, price catalog guards (too few models, big drop, price jump), refresh off with `BAUHERR_PRICES_REFRESH=0` | partly |
| UI (happy-dom) | 28 | 143 | component render logic: inbox cards/steer/pending-undo, image gallery, decision comment, diff block, stage navigation (default tab = stage waiting on owner, unknown query ignored), releases page, request story/rows, retro outcome | no (SPA stays; keep as vitest, outside Rust scope) |
| Structural | ~23 | ~62 | section 7 | no |
| Migrations/schema | ~17 | ~28 | section 7 | yes |

8b. e2e (Playwright) specs and flows (50 specs, ~160 tests; need seeded DB via scripts/seed-*.ts and, for `@fake-forge`, FakeBackend server mode)

| Spec | Flow |
|---|---|
| shell, a11y(8), admin-pages(7), settings(5), selects, people, product-owner(3), oidc(6, fake IdP), workspace-delete, memory-editor(4), gateway | sign-in, nav/palette (Ctrl+K), axe WCAG 2.2 AA light/dark, Admin-only pages 404 for Bauherr, agent key shown once, settings forms, role-scoped pages, OIDC login/refusal, workspace archive+restore, document versions diff |
| factory, board-lanes(5), board-relations(6), factory-reorder(4), chunks(4), stage-navigation(5), ticket(19), ticket-refs, ticket-relations(5), brief-chat, brief-grill(6), brief-mockup, ticket-suggestion, result-proof, reviewer, comment-handover, inbox-keys(6), inbox-steer, insights(2), retro(3), conversation, chat-behaviour, copy-prompt, session-connect, gallery(8), request-story, request-comments, request, requests-page(4), requests-bauherr, readiness(4), releases-check, connect(4), connection-webhook, repo-files, product-settings(20), perf, perf-load | owner journeys: board, Inbox j/k/Enter, drag/keyboard reorder persists, Show more paging (50 inbox/30 lane), Brief approve / grill Q&A with fake model, relations, Result accept/send-back, Stop run, steer, gallery on phone/desktop, Product connect + switch on, readiness, forge-call counting (render makes no forge call), perf budgets |

e2e behaviours worth keeping in the port (smoke subset, ~25 tests): sign-in/out, board stages render, drag persists after reload, Inbox keys, Brief decision -> Build queued, Result accept ends ticket, PO sees only own product, Admin 404 for Bauherr, workspace archive/restore, OIDC PO login, agent key shown once, no-forge-call-on-render, one perf budget. The other a11y/layout/viewport specs test the SPA and are independent of Rust.

## 9. Recommended Rust test strategy (far fewer lines, same coverage)

1. Layers: (a) pure `#[test]` table tests for fold/decide/gate/verify-gate/readiness/semver/time-split/rank/oidc-claims/status-words (keep ~all 550 micro-cases, as arrays of `(input, expected)`; port from `SAMPLES`); (b) `#[sqlx::test]` integration tests (each test gets own fresh DB from `migrations/`; sqlx creates+drops, parallel by default, no template/prune/suffix machinery: delete `test-db.ts` 173 lines, `bun-preload`, `scripts/test.ts`, `schema-build`, `build-template-db`); (c) axum `tower::ServiceExt::oneshot` route tests (no server socket); (d) runner tests with real `git` in `tempfile` + bare remote, no CGI server (use `file://`; keep one http-backend test only if smart-HTTP auth is ported); (e) Playwright smoke only.
2. Harness: one `TestApp { pool, clock: FakeClock, forge: FakeForge, merge: RecordingMerge, agent: ScriptedAgent }` builder; `app.fresh_ticket()`, `app.work(role, result)`, `app.owner()`. Traits for `Clock`, `Forge`, `Merge`, `Llm`, `Agent` injected (the TS harness already injects `now`, `merge`, `configFor`, reader). Port FakeBackend (packages/adapters fake-*.ts) as `bauherr-forge::fake` behind cargo feature `fakes`.
3. Use `insta` snapshots for rendered text (pull description, release notes, gateway config yaml, status comment, review text) replacing many string-equality tests.
4. Concurrency tests: `tokio::join!` two identical `decide`/`submit`; assert one `Ok`, one `Stale`; the DB unique-live-run index is the guard.
5. Access matrix: one test iterates the router's route table x roles (anon, PO, bauherr, admin, other-workspace), expectation table in one const; unlisted route fails the test (replaces 4 guard-test files + 200 lines of lists).
6. Import rehearsal (replaces all migrations-* and schema-parity): `import_payload_dump` test loads a small anonymised fixture dump into the old schema, runs importer, asserts counts/ids/stage/record JSON and that fold(events) == stored stage.
7. Drop: all section-7 high items. Expected size: tests ~2.5-3.5k Rust lines vs 35.5k TS lines (harness ~400 vs ~4k lines), target >= 85 % of behaviour checklist rows in 8a retained.
8. CI: `cargo test` needs Postgres (docker service); `cargo clippy -D warnings`, `cargo deny`; SPA: vitest for tests/ui (143) unchanged; Playwright smoke separate job.

## 10. Gotchas and open questions

- `--parallel` is mandatory in TS because `mock.module` leaks; Rust has no equivalent so drop the guard, but tests that set env vars (`DATABASE_URL`, `GATEWAY_ADMIN_URL`) must become config structs passed in.
- Template DB trick makes ~130 DB files affordable (Payload schema push takes seconds). With sqlx migrations applied per test, cost is ~50-150 ms per test; use `sqlx::test(migrator=...)` plus a `TEMPLATE` DB if >1k DB tests remain.
- Tests encode many prod incident regressions in titles (login deadlocks with pool exhaustion, 502-hidden merge, "Merge already in progress", late forge index, reclaim deadlock `stale-jobs`): keep these as named regression tests.
- Time: all domain functions take `now`; Rust must keep `Clock` injection (do not call `Utc::now()` in core).
- `stale-jobs`, `task-slug-migration`, `expire-task`, `forge-hold-tasks` test Payload Jobs queue (payload_jobs, enum sync, reclaim of orphaned scheduled tasks). Need a replacement design (tokio schedulers + `FOR UPDATE SKIP LOCKED` table): open question whether to keep a jobs table at all.
- `login-rest/login-sessions/account-lock` assert Payload-specific behaviours (REST login parity, GraphQL off, API-key lock). The port defines its own auth (cookie sessions, argon2, lock-out rules); decide the rules before porting these 4 files: keep only rate-limit (10 failed/IP, trusted-proxy hops), parallel-login-keeps-sessions, locked key refused.
- Guard lists reference Next server actions; in the port every mutation is an axum route, so lists become the router table; open question: derive roles from route metadata (middleware layer per route group) so test is generated, not hand-listed.
- e2e seeding scripts (17 `seed-*.ts`) use Payload local API; port as SQL fixtures or a `bauherr seed e2e` subcommand.
- `fake-oidc.ts` (82 lines) is a standalone Node server: keep as is (JS test tool) or port to a Rust test binary.
- `perf.spec` budgets (PENDING_MS/CONTENT_MS, 2,806-ticket dataset) become Rust-side benchmark or stay Playwright; open question.
- Not read in full: ~270 test bodies were sampled (titles for all, first ~60 lines for the harness files and ~25 representative files) given 35k lines; behaviour lists in 8a come from every file's test titles, not from every assertion.
- Package tests (outside this scope): packages/adapters/test 20 files, packages/runner/test 6, packages/cli/test 2.
