# Slice wiring: notes

Code: `crates/server/src/{main.rs,state.rs}`, `jobs/` (was `jobs.rs`), `api/{health,shell}.rs`.
Tests: `crates/server/tests/{wiring,worker,worker_jobs,shell}.rs`, helpers in `tests/worker_support/`.

## What runs

- `bauherr serve`: JSON logs, pool, `AppState::live`, axum on `0.0.0.0:PORT`, ends on SIGTERM or SIGINT after open requests.
- `bauherr worker`: `jobs::Worker::run`, a tick every 5 s. A tick takes `pg_try_advisory_xact_lock(146, 0)`; the holder starts every due schedule, one after the other; then every worker claims up to 10 due jobs. A signal lets the running handler finish and starts no other.
- `bauherr hook pre-tool-use --policy <json>`: prints `bauherr_runner::guards::pre_tool_use(stdin, policy)`.
- `jobs::Handlers::standard()` has handlers for `reclaim-jobs`, `resync-knowledge`, `watch-gateway`, `refresh-prices`, `purge-workspaces`, `measure-cost`, `prune-request-logs`.

## Open handlers (schedule or job kind: the TypeScript it must call)

Each records the error `no handler`; such a schedule turns `/api/health` to 503 once its allowed gap after its first start has passed (5 minutes for the four that run every minute).
Register with `Handlers::standard().register(name, handler)` in `jobs/handlers.rs`.

| Name | TypeScript |
|---|---|
| `expire-runs` | `expireRuns(engineDeps(payload))` of `core/submit.ts` (`leases::expire`, the `run.expired` event, `advance` per record) |
| `sync-mirror` | `syncSources(payload, { ...defaultDeps(payload), afterStored: afterSync(payload) })` of `core/mirror/sync.ts`; `afterSync` = `enterIssues`, `reactToItems` (`jobs/intake.ts`) |
| `intake-sweep` | `enterIssues`, `reactToOpenRecords`, `remindReporters(deps, writer)`, `resumeParked(deps, null)`, `sendHeld(deps)` (`jobs/intake.ts`) |
| `check-readiness` | `refreshReadiness(payload, defaultDeps(payload), null)` of `core/readiness/refresh.ts` |
| `advance-releases` | `createReleaser(payload).advanceRunning()` of `core/releases/job.ts` |
| `mirror-item` (job) | `mirrorItemTask` of `core/jobs.ts`: payload `{source, kind, number}`, `liveSource`, `refreshItem`, then `afterSync`; enqueue with `supersede_key` `mirror-item:<source>:<kind>:<number>` |

## Needs from other slices

- Forge writer: the real `state::Merge` (`mergeVia` of `jobs/engine-deps.ts`). `AppState::live` holds a placeholder that answers `MergeError::NotReady`.
- Views: an `api::shell::SidebarSource` (`waitingOnOwner` of `core/views/owner.ts`, `noAgentConnected` of `core/views/holds.ts`) in place of `shell::EmptySidebar` in `api/mod.rs`. Until then `Me.waitingOnYou` is 0 and `Me.holds` is `[]`.
- Runner: `bauherr_runner::start_pool` with `config.max_runs` inside `work` of `main.rs`, once `bauherr_runner::Server` is implemented; stop it next to `worker.stop()`.
- Seed: the shared fake forge for `BAUHERR_E2E_FAKE_FORGE` (`Connector::with_fake`). With the flag set `AppState::live` refuses to start.
- ts-rs: `Me`, `WorkspaceRef`, `NoAgentHold` are not exported; `web/src/api/types/pages.ts` keeps the hand-written `Me`.

## Integration items closed

- Health probe takes any HTTP answer as alive.
- `Config::public_url()` and `Config::public_url_is_set()`; `oidc::missing` names `PUBLIC_URL` (the auth deviation "OIDC is on with the default `PUBLIC_URL`" is gone).
- Warning for `TRUSTED_PROXY_HOPS=0` at the start of `serve`.
- `serve`, `worker`, `hook pre-tool-use`.
- `AppState.gateway`, `GatewayLlm`, `Connector` as `Forges`; `Merge` is the placeholder.
- `GET /api/me`, `POST /api/workspace/select`.
- Expired sessions are deleted by `reclaim-jobs`.
- `gateway::cost_store::Attribution` is implemented by `jobs/cost.rs` over `bauherr_core::runs::cost`.

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `jobs/schedule.rs#stale_schedules` (TS `lib/health.ts#staleTasks`) | A schedule that never started is never stale: a worker that never ran leaves `/api/health` green | Answer 503 when no schedule started within 5 minutes of the server's start |
| `jobs/worker.rs` (TS `retries: 0`) | A failed schedule waits for its next cron time, a failed job is never tried again | Retry a job with back-off before it stays `failed` |
| `api/shell.rs#select_workspace` (TS `selectWorkspace`) | An unknown slug answers 204 like a known one | Fine for the switcher; 404 would tell a stale tab |
| `jobs/handlers.rs#resync_knowledge` (TS `resyncKnowledge`) | Only the first 1000 live Workspaces are indexed, without a word | Page through all |

## Dropped

| Item | Why |
|---|---|
| `reclaimStaleJobs`, `STALE_JOB_MS` as a reclaim age, `syncJobEnums`, `scripts/reclaim-orphans.ts`, the `run-agent` task | Payload queue glue (run-jobs-runner 7, high). The schedule name `reclaim-jobs` stays and cleans the new tables |
| Startup grace of `staleTasks` (a task without rows is stale once a sibling with the same cron completed twice) | A schedule gets its row at its first start, so "no row" only means "not started yet" |
| `.next/BUILD_ID` time in `appVersion` | Next build marker |
| `scripts/jobs-runs.ts` | `work` in `main.rs`; the Runner pool comes with the `Server` implementation |

## Reduce later

| Item | Why |
|---|---|
| `jobs/cost.rs` and the trait `gateway::cost_store::Attribution` | `gateway::cost_store` and `bauherr_core::runs::cost` define the same five types; let the gateway use the core types and call `attribute` directly |
| `api::shell::SidebarSource`, `EmptySidebar` | One implementation once the views exist; call it directly |
| `api::shell::{NoAgentHold, StageQueue}` | Belong to the holds view |
| `sweep_sessions` in `jobs/handlers.rs` | Belongs to `auth::sessions` |
| `jobs::Outcome` boxes any error | A handler error is only logged and stored as text |

## Deviations

| What | Reason |
|---|---|
| Due schedules run one after the other under one lock per tick | DECISIONS 5. Payload ran up to 10 at once, each under its own concurrency key; a slow `sync-mirror` now delays the others |
| Jobs are claimed outside the tick lock | The lease is their lock; a second worker works the queue while the first runs schedules |
| A handler is cut off after 60 minutes: `timed out after 3600s` | Payload had no timeout and reclaimed a job without progress after `STALE_JOB_MS`; the job lease is the timeout plus a minute |
| A job whose lease ran out three times fails with `reclaimed: no progress` | Asked for by the task; no TypeScript twin |
| Failed jobs are deleted after 7 days | Asked for by the task; Payload kept them |
| `schedules.last_finished_at` is set at the first start ever, then only by a completion | The stale rule counts from the last completion or, before any, the first start (`last ?? first`); the schema has no column for the first start |
| A schedule that never started is due at its first cron time after the worker's start; after a pause it runs once | Payload queued the next cron time when it started |
| A handler that panics records `crashed: ...` and the loop goes on | It runs as its own task |
| `bauherr hook`: a policy that does not parse exits 2 | Exit 2 blocks the tool call; any other failure code would let it through |
| Logs are JSON lines on stdout; `LOG_LEVEL` is a `tracing` filter | Payload logged with pino |
| The cookie `bauherr-ws` carries `Secure` when `PUBLIC_URL` is https | Written with `auth::cookies::set` |
| `GET /api/me` uses the `ProductOwner` extractor | It carries the Workspaces; every role passes, no session is 401, as `Session` |
| `app_version` reads `BAUHERR_BUILD_DATE` as RFC 3339 or `YYYY-MM-DDTHH:MMZ` | `new Date()` took more forms |
| `serve` does not migrate | The compose file runs `bauherr migrate` first |

## Files of other owners I changed

- `config.rs`: `public_url` is private and optional; `public_url()`, `public_url_is_set()`.
- `auth/cookies.rs`, `auth/oidc/mod.rs`: read `public_url()`; `missing` has the `PUBLIC_URL` branch and its test cases.
- `api/mod.rs`: `pub mod shell`, one `.merge(...)` line.
- `tests/common/mod.rs`: `AppState.gateway`.
- `tests/api.rs`: the probe test follows the new probe.
- `tests/auth_matrix.rs`: two rows.
