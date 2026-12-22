# Design: module ownership and shared infrastructure

Binding input: `port/DECISIONS.md`. Contracts: `port/design/{schema,forge,api}.md`.
TypeScript paths are relative to `apps/server/src/`; those that start with `scripts/`, `tests/` or `next.config.ts` are
relative to `apps/server/`, those that start with `packages/` to the repository root.
Specs are files in `port/spec/`. A module file that is empty today is owned by whoever implements its row.

## 1. `crates/core` (`bauherr-core`): pure, no IO, time as an argument

| Rust file | Replaces | Spec |
|---|---|---|
| `events.rs` | `core/events.ts` | kernel |
| `state.rs` | `core/state.ts` | kernel |
| `fold.rs` | `core/fold.ts` | kernel |
| `lifecycle.rs` | `core/lifecycle.ts` (without `fingerprint`), `core/caps.ts`, `core/gate.ts`, `core/deploy.ts`, rules of `core/result-gate.ts` and `core/auto-accept.ts` | kernel |
| `decisions.rs` | `core/decisions.ts`, pure parts of `core/decide.ts` (`mayDecide`, `droppedOf`, `notPlanned`) and `core/answers.ts` | kernel |
| `fingerprint.rs` | `fingerprint` of `core/lifecycle.ts` | kernel |
| `limits.rs` | `core/limits.ts`, `core/conversations/limits.ts`, size constants of `core/attachments/image.ts` | kernel, api.md 1.5 |
| `record/schema.rs` | `core/record/schema.ts`, `core/record/findings.ts`, `core/record/state-table.ts` | readiness-record-relations |
| `record/guard.rs` | `core/record/guard.ts` | readiness-record-relations |
| `record/drop.rs` | `core/record/drop.ts` | readiness-record-relations |
| `record/diff.rs` | `core/record/diff.ts` | readiness-record-relations |
| `text/status.rs` | `core/forge/status.ts`, `core/conflict-note.ts` | forge-mirror |
| `text/pull.rs` | `core/forge/pull-description.ts` | forge-mirror |
| `text/review.rs` | `core/forge/review-text.ts` | forge-mirror |
| `text/disclosure.rs` | `core/forge/disclosure.ts` (disclosure line, body hash, stage-label plan), `packages/adapters/src/stage.ts` | forge-mirror |
| `text/markdown.rs` | escaping half of `core/requests/markdown.ts` | intake-refine-requests |
| `intake.rs` | `core/intake/{select,facts,questions,posted}.ts`, pure parts of `adopt.ts`, `timing.ts` (`reporterDue`), `candidates.ts` (`classify`) | intake-refine-requests |
| `refine.rs` | `core/refine/{context,output,patch,refs,answer,view}.ts` | intake-refine-requests |
| `requests.rs` | `core/requests/{fields,questions,reply,similar}.ts`, pure parts of `comments.ts`, `view.ts` | intake-refine-requests |
| `relations.rs` | `core/relations/{types,rules,proposal}.ts`, pure parts of `blockers.ts`, `parts.ts` | readiness-record-relations |
| `readiness.rs` | `core/readiness/{checks,release-checks,fix,held-up}.ts`, semver helpers of `release-facts.ts`, `lib/path-sets.ts` | readiness-record-relations |
| `retro.rs` | `core/retro/{schema,changes,prompt,outcome,outcome-edit}.ts`, `core/memory.ts`, `core/memory-sections.ts` | retro-insights-releases, kernel |
| `insights.rs` | `core/insights/outliers.ts`, pure parts of `range.ts`, `figures.ts` | retro-insights-releases |
| `releases.rs` | `core/releases/{version,notes-areas,notes-text,forge-text,run-steps}.ts`, pure parts of `notes.ts`, `ready.ts` | retro-insights-releases |
| `views.rs` | `core/views/{labels,timeline,status,card-meta,run-health,run-feed,activity,positions,decision,reorder,time-split,insights}.ts`, prettifier of `failures.ts`, `core/instruction-files.ts` | views |
| `runs.rs` | `core/run/{schema,steps,role-view,tiers,errors}.ts`, `core/run/mcp/attach-rules.ts`, option lint of `core/run/mcp/ask.ts`, attribution rules of `core/cost.ts` | run-jobs-runner |
| `stages.rs` | `core/module.ts`, `modules/{intake,brief,build,review,verify}/module.ts`, `core/review-result.ts`, `core/verify-result.ts` | kernel 3.19, intake-refine-requests |

Dependencies: `serde`, `serde_json`, `chrono`, `thiserror`, `sha2`. `ts-rs` and `schemars` come in with the first view
type and the first result schema; say so in that commit.

## 2. `crates/forge` (`bauherr-forge`)

Owner per file and behaviour: `port/design/forge.md` section 6. TypeScript origin, all under `packages/adapters/src/`
(by file name; forge.md and the two adapter specs are the rule):

| Rust file | Replaces | Spec |
|---|---|---|
| `types.rs`, `port.rs` | `contracts.ts`, `forge-fields.ts`, `github-error.ts` | adapters-github 2, forge.md 1 to 3 |
| `text.rs` | `closing-issues.ts`, `body-convention.ts` | adapters-github 3.4, adapters-gitlab-fake 3.2 |
| `probe.rs` | `release-probe.ts` | adapters-github |
| `http/mod.rs`, `http/retry.rs`, `http/etag.rs`, `http/budget.rs` | `http.ts`, `retry.ts`, `github-api.ts`, `gitlab-api.ts` | forge.md 5 |
| `github/mod.rs` | `github.ts`, `github-backend.ts` | adapters-github |
| `github/auth.rs` | `github-auth.ts` | adapters-github |
| `github/issues.rs` | `github-tickets.ts` | adapters-github |
| `github/pulls.rs` | `github-pulls.ts` | adapters-github |
| `github/repo.rs` | `github-forge-base.ts` | adapters-github |
| `github/releases.rs` | `github-releases.ts` | adapters-github |
| `github/wire.rs` | `github-mappers.ts`, `wire.ts` | adapters-github 4 |
| `gitlab/mod.rs` | `gitlab.ts`, `gitlab-backend.ts` | adapters-gitlab-fake |
| `gitlab/issues.rs` | `gitlab-tickets.ts` | adapters-gitlab-fake |
| `gitlab/pulls.rs` | `gitlab-merge-requests.ts` | adapters-gitlab-fake |
| `gitlab/merge.rs` | `gitlab-merge-train.ts`, merge half of `gitlab-merge-requests.ts` | adapters-gitlab-fake 3.4, 3.5 |
| `gitlab/repo.rs` | `gitlab-forge-base.ts` | adapters-gitlab-fake |
| `gitlab/releases.rs` | `gitlab-releases.ts` | adapters-gitlab-fake |
| `gitlab/wire.rs` | `gitlab-mappers.ts` | adapters-gitlab-fake 2.3 |
| `fake/mod.rs` | `fake.ts`, `fake-forge.ts` | adapters-gitlab-fake 2.5, forge.md 4 |
| `fake/state.rs` | `fake-state.ts`, `fake-forge-kit.ts` | same |
| `fake/issues.rs` | `fake-tickets.ts` | same |
| `fake/pulls.rs` | `fake-forge-pulls.ts`, `fake-forge-pull-lists.ts`, `fake-forge-merges.ts`, `fake-forge-reviews.ts` | same |
| `fake/repo.rs` | `fake-forge-branches.ts`, `fake-forge-files.ts`, `fake-forge-facts.ts` | same |
| `fake/releases.rs` | `fake-forge-releases.ts`, `fake-forge-drafts.ts` | same |
| `fake/hooks.rs` | the setters of the `fake-*.ts` files, plus `fail`, `clear_failures`, `calls`, `set_budget` | forge.md 4 |

Not ported: `github-merge-queue.ts`, `index.ts`.
`fake/mod.rs` holds a placeholder today: `FakeForge::new(FakeOptions)` exists and both traits are implemented, but every
method answers `ForgeError::Unexpected("fake forge: <op> is not ported yet")`. Keep the two names when filling it in:
`crates/server/tests/common` builds on them.

## 3. `crates/runner` (`bauherr-runner`)

| Rust file | Replaces | Spec |
|---|---|---|
| `lib.rs` | the run state machine: `jobs/runner/{work,workdir,heartbeat,pool}.ts` | run-jobs-runner 3.5, 3.6, 3.10 |
| `server.rs` | `jobs/runner/types.ts` and every call `work.ts`, `plan.ts`, `proofs.ts` make into leases, submit, handover, proofs, writer | run-jobs-runner 2.1, 3.6 |
| `clone.rs` | `packages/runner/src/clone.ts` | run-jobs-runner 2.7 |
| `claude.rs` | `packages/runner/src/{agent,execute}.ts`, spin detection of `hooks.ts` | run-jobs-runner 3.9, 9.1 |
| `guards.rs` | `packages/runner/src/guards.ts`, PreToolUse half of `hooks.ts` | run-jobs-runner 3.9 |
| `proxy.rs` | `packages/runner/src/proxy.ts` | run-jobs-runner 3.9 |
| `seal.rs` | push and facts of `jobs/runner/plan.ts`, proof commands of `jobs/runner/proofs.ts` | run-jobs-runner 3.6a, 3.6b |
| `uid_pool.rs` | `packages/runner/src/identity.ts` | run-jobs-runner 3.9 |

## 4. `crates/server` (`bauherr-server`, binary `bauherr`)

| Rust file | Replaces | Spec |
|---|---|---|
| `main.rs` | `scripts/jobs-runs.ts`, `scripts/reclaim-orphans.ts`, dispatch of `packages/cli/src/cli.ts` | cli-pack-deploy-ci |
| `config.rs` | `lib/db-pool.ts` (`envInt`), `secret()` of `lib/secrets.ts`, every `process.env` read | section 5 of every spec |
| `db.rs` | `lib/db-pool.ts`, `core/conn.ts`, `src/migrations/*` | data-model, kernel |
| `error.rs` | the error classes as they reach HTTP: `core/{record,run,forge,requests,readiness}/errors.ts` | api.md 1.2 |
| `clock.rs` | `now` of `jobs/engine-deps.ts` and of the test harnesses | tests 3b |
| `state.rs` | `AdvanceDeps` of `core/engine.ts`, `core/retro/model.ts`, `backendFor` of `lib/adapters.ts` | kernel, retro-insights-releases 5 |
| `api/mod.rs` | route registration of `app/api/**`, `next.config.ts`, `proxy.ts` | api.md 1.1 |
| `api/csrf.rs` | new | DECISIONS "API and UI", api.md 1.1 |
| `api/extract.rs` | `app/(app)/lib/session.ts`, `app/(app)/components/AdminOnly.tsx`, `resolveAgentKey` of `lib/api-key.ts` | api.md 1.7 |
| `api/health.rs` | `app/api/health/route.ts` | lib-auth-api 2.4 |
| `jobs.rs` | `jobs/index.ts`, `lib/schedule.ts`, `lib/health.ts`, `core/jobs.ts`, `core/expire-task.ts`, `core/hooks/queue.ts` | run-jobs-runner 3.5, lib-auth-api 3.5 |
| `store.rs` | `core/record/store.ts`, `core/run/store.ts`, `core/memory-documents.ts`, `collections/*` (rows and hooks of workspaces, products, connections), `lib/settings-guards.ts`, `lib/workspace-delete.ts`, `app/api/changes/route.ts` | data-model, readiness-record-relations, schema.md |
| `auth.rs` | `lib/{oidc,oidc-session,login-lock,people,person,api-key}.ts`, `collections/{bauherren,bauherren-hooks,access,agent-keys,locks}.ts`, `app/(app)/auth/oidc/*`, the login actions | lib-auth-api, research/auth-mcp-secrets |
| `secrets.rs` | `encrypt`, `decrypt` of `lib/secrets.ts`, `collections/seal.ts` | lib-auth-api |
| `gateway.rs` | `lib/gateway*.ts`, `lib/providers/*`, `lib/prices.ts`, `lib/price-catalog.ts`, `core/cost-store.ts`, `jobs/measure-cost.ts`, `jobs/prune-request-logs.ts`, `app/(app)/lib/retro-model.ts` (the `Llm` implementation) | lib-auth-api |
| `engine.rs` | `core/{engine,decide,submit,effects,deferred,ask,stop,archive,gate-facts}.ts`, stores of `auto-accept.ts`, `answers.ts`, `jobs/engine-deps.ts`, `lean.ts` | kernel |
| `forge_io/writer.rs` | `core/forge/{writer,write-session,write-store,relation-writes,release-writes,branch-update,merge-pending,merge-refusal,errors,stack}.ts` | forge-mirror |
| `forge_io/reader.rs` | `core/forge/reader.ts`, `lib/adapters.ts`, `lib/connection.ts` | forge-mirror, lib-auth-api |
| `forge_io/limits.rs` | `core/forge/limits.ts` | forge-mirror |
| `mirror.rs` | `core/mirror/*.ts`, `core/hooks/{receive,reduce,store,verify}.ts` | forge-mirror, kernel |
| `intake.rs` | `core/intake/{candidates,enter,held,pacing,timing,facts-store,connected}.ts`, SQL of `adopt.ts`, `jobs/intake.ts` | intake-refine-requests |
| `refine.rs` | `core/refine/{turn,mockup,mirror}.ts` | intake-refine-requests |
| `requests.rs` | `core/requests/{turn,store,view,actions,send,comments,issue-comment,handover}.ts`, link signing of `markdown.ts` | intake-refine-requests |
| `conversations.rs` | `core/conversations/{store,files}.ts` | kernel |
| `attachments.rs` | `core/attachments/{store,image,pairs,body}.ts` | kernel |
| `readiness.rs` | `core/readiness/{release-facts,load,view,refresh,job,last-check,suggest,ticket,tickets,not-started}.ts` | readiness-record-relations |
| `relations.rs` | `core/relations/{store,relate,sync,forge-link,forge-ops,keep}.ts`, SQL of `blockers.ts`, `parts.ts` | readiness-record-relations |
| `retro.rs` | `core/retro/{apply,converse,history,opening,store}.ts` | retro-insights-releases |
| `insights.rs` | `core/insights/{figures,range,report}.ts` | retro-insights-releases |
| `releases.rs` | `core/releases/{job,live,merged,notes-store,notes,panel,ready,run-store,run,state,view}.ts` | retro-insights-releases |
| `knowledge.rs` | `lib/knowledge.ts` | lib-auth-api 3.6 |
| `alerts.rs` | `core/alerts/*.ts` | kernel |
| `steer.rs` | `core/steer/*.ts` | kernel |
| `views.rs` | the SQL-backed files of `core/views/*.ts`, loaders of `app/(app)/lib` that move behind the API | views, api.md 3 |
| `runs/leases.rs` | `core/run/leases.ts`, `jobs/runner/{index,deps}.ts`, clone half of `jobs/runner/plan.ts`; implements `bauherr_runner::Server` | run-jobs-runner 2.1, 3.5 |
| `runs/tools.rs` | `core/run/mcp/*.ts`, `core/run/{context,pack,source,beat}.ts` | run-jobs-runner 2.4, 2.5 |
| `mcp.rs` | `app/mcp/route.ts` | lib-auth-api, api.md rows 124, 125 |
| `import.rs` | new | DECISIONS "Data", schema.md 5 |
| `seed.rs` (feature `fake-forge`) | `lib/fake-forge.ts`, `scripts/seed-*.ts`, `app/api/fake-forge/route.ts` | tests 8b, cli-pack-deploy-ci |
| `cli.rs` | `packages/cli/src/{cli,preflight,render,lint}.ts` | cli-pack-deploy-ci |
| `tests/common/mod.rs` | `tests/core/{db,harness,fixtures}.ts`, `tests/helpers/*` | tests 2, 9 |

Not ported: `payload.config.ts`, `collections.ts`, `core/collections.ts`, `core/mirror/collections.ts`, `lib/db-session.ts`,
`lib/fake-guard.ts` (cargo feature `fake-forge`), `lib/forge.ts`, `app/(payload)/**`.

## 5. Shared infrastructure: use these, write no second one

### 5.1 `bauherr_server::config`

| Item | Signature | Notes |
|---|---|---|
| `Config` | `#[derive(clap::Parser)]`, flattened into `serve` and `worker` | Every surviving env var; field docs name the meaning. Call `.normalized()` once after parsing: an empty optional value becomes `None` |
| `Config::keys` | `fn keys(&self) -> anyhow::Result<Keys>` | `SECRET_KEY`, else `PAYLOAD_SECRET`; `ENCRYPTION_KEY`; a `_FILE` variable wins and is trimmed |
| `Keys` | `{ secret_key: Secret, encryption_key: Secret }` | In `AppState.keys` |
| `Secret` | `Secret::new(v)`, `.expose() -> &str` | `Debug` prints `Secret(***)` |
| `Config::version`, `commit` | `fn(&self) -> &str` | `dev` and `unknown` when empty; commit is 7 characters |
| `Config::public_origin` | `fn(&self) -> String` | `PUBLIC_URL` as an `Origin` header value |
| `DatabaseConfig` | `{ database_url: Secret, database_pool_max: u32, database_pool_timeout_ms: u64 }` | Flattened into `migrate`, `import`, `seed` |
| `OidcConfig::client_secret` | `fn(&self) -> anyhow::Result<Option<Secret>>` | `OIDC_CLIENT_SECRET(_FILE)` |
| `GatewayConfig::public_url`, `prices_refresh` | `fn(&self) -> String`, `fn(&self) -> bool` | |

Dropped variables: `BAUHERR_TEST_BUILD`, `BAUHERR_TEST_SCHEMA_READY`, `BAUHERR_ENABLE_ADMIN`, `NODE_ENV`. New: `SECRET_KEY`,
`WEB_DIST`. `BAUHERR_E2E_FAKE_FORGE` and `BAUHERR_E2E_OIDC_INSECURE` exist only with cargo feature `fake-forge`.

### 5.2 `bauherr_server::db`

| Item | Signature |
|---|---|
| `connect` | `async fn connect(config: &DatabaseConfig) -> Result<PgPool, sqlx::Error>` |
| `MIGRATOR`, `migrate` | `static MIGRATOR: Migrator`; `async fn migrate(pool: &PgPool) -> Result<(), MigrateError>` |
| `transaction` | `async fn transaction<T, E, F>(pool: &PgPool, work: F) -> Result<T, E> where F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>, E: From<sqlx::Error>` |
| `with_record_lock` | same shape plus `record_id: i64` before `work` |

`with_record_lock` takes `pg_advisory_xact_lock(145, hashtext(id))` and runs `work` in that transaction: use it for
`advance` and for everything the TypeScript did in `inLockedRecord`. The lock ends with the transaction. It holds one
pooled connection for as long as `work` runs, so a forge or model call inside it keeps that connection busy.
Call: `db::with_record_lock(&pool, id, async |conn| { ... }).await`. Query functions take `impl PgExecutor<'_>` (one
statement) or `&mut PgConnection` (several), so they run on the pool and inside a transaction.

### 5.3 `bauherr_server::error`

| Variant | Status | Body |
|---|---|---|
| `ApiError::NotFound` | 404 | empty; also "no access" |
| `ApiError::Unauthorized` | 401 | `{"error":"Sign in first."}` |
| `ApiError::Invalid(sentence)` | 400 | `{"error": sentence}` |
| `ApiError::Stale(sentence)` | 409 | `{"error": sentence}` |
| `ApiError::Refused(status, sentence)` | given | `{"error": sentence}`; for 410, 413, 415, 429, 502 |
| `ApiError::Internal(boxed error)` | 500 | `{"error":"Something went wrong."}`, cause logged |

`ApiError` is the server crate's one error enum; `error::Result<T>` is its alias; `?` turns a `sqlx::Error` into `Internal`.
A domain refusal the UI shows as a sentence is not an error: the handler answers 200 with `ActionResult` or `FormState`
(api.md 1.3).

### 5.4 `bauherr_server::clock`

`trait Clock { fn now(&self) -> DateTime<Utc> }`, `SystemClock` (cut to milliseconds, as `timestamptz(3)` stores),
`FixedClock::new(at)`, `.set(at)`, `.advance(TimeDelta)`. No `Utc::now()` anywhere else; core takes `now` as an argument.

### 5.5 `bauherr_server::state`

| Item | Signature |
|---|---|
| `AppState` | `{ pool: PgPool, config: Arc<Config>, keys: Arc<Keys>, clock: Arc<dyn Clock>, forges: Arc<dyn Forges>, llm: Arc<dyn Llm>, merge: Arc<dyn Merge>, started_at: DateTime<Utc> }`, `Clone` |
| `Forges` | `async fn forge(&self, connection_id: i64) -> Result<Arc<dyn Forge>, ApiError>` |
| `Llm` | `async fn complete(&self, workspace_id: i64, tier: Tier, system: &str, turns: &[ChatTurn]) -> Result<String, LlmError>` |
| `LlmError` | `ModelNotConnected(String)`, `ModelUnavailable(String)` |
| `Tier`, `ChatRole`, `ChatTurn` | `Cheap, Standard, Strong`; `User, Assistant`; `{ role, content }` |
| `Merge` | `async fn merge(&self, target: &MergeTarget) -> Result<String, MergeError>` |
| `MergeTarget`, `MergeError` | `{ record_id, repo, pr, head_sha }`; `Forge(ForgeError)`, `NotReady(String)` |

`Llm::complete` returns the model's text. Callers ask for JSON in `system` and keep their own parser and sentences
(`parseRefine`, `parseReply`). Only `forge_io` calls `state.forges`: other modules get a read view from `forge_io::reader`
and write through `forge_io::writer::ForgeWriter`, whose constructor is private to that module.

### 5.6 `bauherr_server::api`

| Item | Signature | Notes |
|---|---|---|
| `router` | `fn router(state: AppState) -> Router` | `/api`, `/assets` (real 404), SPA `index.html` for every other path; unknown `/api/*` is an empty 404; 1 MiB body limit; `Cache-Control: no-store` unless the handler sets one |
| `session_routes`, `open_routes` | private `fn() -> Router<AppState>` in `api/mod.rs` | An area adds `pub fn routes() -> Router<AppState>` in `api/<area>.rs` and one `.merge(...)` line: cookie-authenticated routes into `session_routes` (CSRF guarded), token, signature and bearer routes into `open_routes` |
| `csrf::guard` | axum middleware, `from_fn_with_state(state, csrf::guard)` | `POST`, `PUT`, `PATCH`, `DELETE`: `Origin` must be `PUBLIC_URL` (else 404 empty), content type `application/json` (else 415) |
| `csrf::origin_only` | axum middleware | For the raw upload `POST /api/conversations/{id}/files` |
| `iso` | `fn iso(at: DateTime<Utc>) -> String` | `2026-11-19T10:00:00.000Z` |
| `health::get`, `HealthBody` | `GET /api/health` | 200, or 503 with `stale` |
| `health::probe` | `fn probe(port: u16) -> std::io::Result<bool>` | Behind `bauherr healthcheck` |
| `extract::{Session, ProductOwner, Bauherr, Admin, AgentKey}` | `FromRequestParts<AppState>`, rejection `ApiError` | Bodies refuse today (401, 404, 404, 404, 401). `auth` fills them in; the `#[expect(clippy::unused_async_trait_impl)]` on each then has to go |
| `extract::{Account, Role, WorkspaceRef, Access}` | data the extractors carry | `ProductOwner`, `Bauherr`, `Admin` wrap `Access { account, workspaces, current }` |

### 5.7 `bauherr_server::jobs`

| Item | Signature | Notes |
|---|---|---|
| `SCHEDULES` | `[Schedule { name, cron }; 12]` | The cron table; names are the old task slugs |
| `Schedule::stale_after` | `fn(&self) -> TimeDelta` | 5 min, three periods, 150 min, 26 h |
| `start_schedule` | `async fn(db, name: &str, now) -> Result<(), sqlx::Error>` | Upserts `last_started_at` |
| `finish_schedule` | `async fn(db, name: &str, now, error: Option<&str>) -> Result<(), sqlx::Error>` | Sets `last_error`; `last_finished_at` only without error |
| `stale_schedules` | `async fn(db, now) -> Result<Vec<&'static str>, sqlx::Error>` | Feeds `/api/health` |
| `enqueue` | `async fn(db, job: &NewJob<'_>) -> Result<i64, sqlx::Error>` | `NewJob { kind, payload, supersede_key, run_at }`; a queued job with the key is replaced |
| `claim` | `async fn(db, now, lease: TimeDelta) -> Result<Option<Job>, sqlx::Error>` | Oldest due first, `SKIP LOCKED`; a running job past `locked_until` is due again |
| `complete` | `async fn(db, job: &Job) -> Result<bool, sqlx::Error>` | Deletes; `false` when the claim was lost |
| `fail` | `async fn(db, job: &Job, error: &str, now) -> Result<bool, sqlx::Error>` | Row stays `failed` |

`db` is `impl PgExecutor<'_>`. Open for the worker implementer: the tick loop with its advisory lock, the handler per
`kind` and per schedule name, a cap on `Job.attempts` for a job that keeps losing its lease, pruning of failed rows.

### 5.8 `bauherr_runner::Server`

`claim`, `heartbeat(lease, Beat)`, `git_token`, `comments`, `proofs`, `submit(lease, Outcome) -> Verdict`, `release`;
types `Lease`, `Work`, `Checkout`, `Beat`, `Proof`, `Sealed`, `Outcome`, `Problem`, `Verdict`, `RunnerError`.
The server opens the pull request inside `submit` from `Outcome::Result.sealed`, so the Runner never calls the forge API.

### 5.9 Tests

| Item | Use |
|---|---|
| `#[sqlx::test] async fn name(pool: PgPool)` | Own migrated database per test. Needs `DATABASE_URL=postgres://bauherr:bauherr@127.0.0.1:54340/bauherr` |
| `mod common;` in `crates/server/tests/<area>.rs` | One test file per area; first line `#![allow(clippy::unwrap_used, clippy::expect_used)]` |
| `TestApp::new(pool)`, `TestApp::with_flags(pool, &["--web-dist", dir])` | Fields `pool`, `state`, `clock` (fixed at `2026-11-19T10:00:00Z`), `forge` (`Arc<FakeForge>`), `llm`, `merge` |
| `app.get(path)`, `app.post(path, &json)`, `app.send(request)`, `app.router()` | `Reply { status, headers, body }`, `.json()`, `.text()`; `post` sends the SPA's `Origin` and content type |
| `app.llm.answer(text)`, `.fail(LlmError)`, `.calls()` | Scripted model, answers in order |
| `app.merge.merged()`, `.refuse(MergeError)` | Merge answers `sha-<pr>` |
| `World::seed(&pool, "alpha")` | Workspace, Admin member, active Product `p`, GitHub Connection, repository and ticket source `acme/app` |
| `workspace`, `account`, `membership`, `assignment`, `product`, `connection`, `repository`, `ticket_source` | Single-row factories, return the id |
| `record(&pool, &world, now, NewRecord { number, stage, waiting_on, data, events })`, `event(...)` | A record with its events |
| `at("2026-11-19T10:00:00Z")`, `NOW`, `ORIGIN_URL`, `REPO` | Constants |

Example: `crates/server/tests/harness.rs`.

### 5.10 Workspace rules

- Add a dependency in the root `[workspace.dependencies]` first, then `name.workspace = true` in the crate.
- Lints: `unsafe_code` forbidden; clippy `all`, `unwrap_used`, `expect_used` deny; `pedantic` warn, and CI passes
  `-D warnings`. `#[test]` functions may unwrap; helper functions in a test file need the `allow` line of 5.9.
- TLS has one provider, aws-lc-rs: `sqlx` `tls-rustls-aws-lc-rs`, `reqwest` `rustls`, `jsonwebtoken` `aws_lc_rs`. A crate
  feature that pulls `ring` makes rustls panic at the first connection.
- `openidconnect` is built without its own HTTP client: pass the workspace `reqwest` client through its closure
  interface; its `reqwest` feature would add a second reqwest (0.12).
- `rmcp` is declared and pinned (`=3.17.0`, compiles with `macros`, `server`, `transport-streamable-http-server`) but no
  crate depends on it yet.
- No `web/` yet, so no type derives `ts_rs::TS` with `#[ts(export)]`. The first view implementer sets
  `TS_RS_EXPORT_DIR` to `web/src/api/types` in `.cargo/config.toml` and adds the serde helper that writes every
  `DateTime<Utc>` field like `api::iso`.
