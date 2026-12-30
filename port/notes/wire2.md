# wire2 port notes

Closes the open connections between the modules. Tests: `crates/server/tests/wire2_flow.rs`, `wire2_worker.rs`.

## Checklist (needs of the slice notes and `port/INTEGRATION.md`)

| From | Need | State |
|---|---|---|
| connect, intake, spine | `Outside::start_refusal`, `parked_near` | closed: `engine/outside.rs` calls `intake::{start_refusal, parked_near}` |
| spine | `Outside::mockup_screens`, `send_back_history`, `checks_state` | closed before this slice |
| connect, intake, mirror | `Neighbours::after_stored` enters issues | closed: `mirror/live.rs` calls `intake::after_stored` |
| connect, readiness, mirror | `Neighbours::save_risk_suggestions` | closed: `readiness::save_risk_suggestions` |
| mirror | `Neighbours::sync_relations` | closed before this slice |
| connect, intake, readiness, wiring | handlers `intake-sweep`, `check-readiness`, `advance-releases` | closed: `jobs/handlers.rs`; `Handlers::standard().open()` is empty and a test holds it there |
| wiring | handlers `expire-runs`, `sync-mirror`, `mirror-item`, `purge-workspaces` | closed before this slice |
| readiness-releases | process `ForgeWriter` on `AppState` | closed: `state.writer`; `state.merge` is the same writer |
| readiness-releases | `Refresh.release_state` | closed in the handler (`releases::ReleaseStates`); open in the route, see Needs |
| runner-server | `AppState.connector` | closed: `state.connector`, the same object as `state.forges` |
| requests-alerts | alert limits in `AppState` | closed: `state.alert_limits`; the route is open, see Needs |
| run-tools | `mcp.rs#engine_of` | closed: the route uses `state.engine` |
| run-tools | `runs/tools/handover.rs` | closed: deleted; `pack.rs`, `heartbeat.rs` use `requests::{unseen_comments, hand_over}` |
| run-tools | `rmcp` | closed: removed from the root `Cargo.toml` |
| runner-server, wiring | `work()` starts the Runner pool with `Parts` | closed: `Parts::of(&state)`, `runs/runner/neighbours.rs` (`pack` = `context_pack(.., deliver false)`, `hand_over` = `requests::hand_over`) |
| runner-server | config field for `claude` | closed: `--claude-bin` / `BAUHERR_CLAUDE_BIN`, default `claude` |
| runner-server | worker start test | closed: `wire2_worker.rs` |
| intake, readiness-releases, refine-steer, run-tools | borrowed copies in `views/` | closed but for two re-exports, see Needs |
| connect | `attachments/store.rs` lock outside the engine's slots | closed: row lock on the record, pool-of-2 test in `tests/attachments.rs` |
| spine | `DATABASE_POOL_MAX` below 2 refused | closed before this slice (`tests/wiring.rs`) |
| wiring | `schedules.first_started_at`, real `Merge`, `SidebarSource` | closed (the first two before this slice, `ViewsSidebar` by the views slices) |
| ship | fixture of the root-only daemon test | changed, not verified, see Deviations |
| task text | engine alert hook (`run.failed`) | nothing to wire: no such hook in the TypeScript or the specs |
| api-settings | `set_state` takes `Extension<Engine>` | open, see Needs |
| api-settings, readiness-releases | `ReadinessActions` (rows 114 to 116) | open, see Needs |
| readiness-releases | row 80 readiness in `ProductPageView`; `api/releases.rs` rows 65 to 71; shared `ActionResult` | open: `api/`, other slices of this round |
| refine-steer, retro | ticket, retro and memory routes | open: `api/`, other slices of this round |
| intake | Product handlers call `intake::mark_connected` | open: `settings/products.rs` has its own copy of the statement, see Reduce later |
| wiring, retro | fake forge and fake model for `BAUHERR_E2E_FAKE_FORGE` | open: seed slice |
| connect, wiring, retro | hand-written web types (`Me`, retro types) | open: web |
| runner-server, ship | image, the 5 root-only runner tests | open: image stage |
| ship | `eval:intake` replacement, browser e2e, docs for `bauherr init` | open: other owners |

## Needs

| Change | File |
|---|---|
| In `set_state` drop `Extension(engine): Extension<Engine>` and call `state.engine.send_deferred(product)`; no layer provides the extension, so the live route answers 500 | `crates/server/src/api/settings/products.rs` |
| An `impl ReadinessActions` over `readiness::{find_finding, refresh_readiness, open_readiness_ticket}` with `state.writer` and `&releases::ReleaseStates(state.pool.clone())`, layered as `Extension(Arc<dyn ReadinessActions>)`; until then the three routes answer "not connected" | `crates/server/src/api/settings/readiness.rs`, `api/mod.rs` |
| Route `POST /api/alerts/{product}` in `open_routes`: `alerts::authorise` then `alerts::handle_alert` with `AlertDeps { pool: &state.pool, writer: &state.writer, keys: &state.keys, clock: state.clock.as_ref(), limits: &state.alert_limits }` | `crates/server/src/api/` (new file), `api/mod.rs` |
| `use crate::steer::find_steer_conversation;` in place of the `views::borrowed` import | `crates/server/src/api/tickets.rs` |
| `use crate::requests::find_request_conversation;` in place of the `views::borrowed` import; then delete `views/borrowed.rs` and its `pub mod` line | `crates/server/src/api/files.rs`, `views/mod.rs` |

## Defects

None new.

## Dropped

- The worker's warning that named schedules without a handler: none is left, a test fails when one appears.
- `LiveNeighbours.enter_issues` and `.save_risk_suggestions` (function hooks for the missing owners).

## Reduce later

- `runs::tools::Deps.engine` is always `&state.engine`; the field can go.
- `requests::mark_delivered` and `intake::mark_connected` have no caller (`settings/products.rs` writes `connected_at` itself).
- `AppState.forges` and `.connector` are one object behind two types.

## Deviations

- An upload locks the record row (`SELECT .. FOR NO KEY UPDATE`) in its transaction instead of the advisory lock: uploads of one record still go one after the other, the advance is not waited for.
- `after_stored` hands a `MirrorError` of intake back unwrapped, so `MirrorError::forge()` still finds the forge refusal that holds a Connection.
- `views/item_hit.rs` is the view type of a search hit (`kind` and `state` as inline unions); `ItemKind.ts` and `ItemState.ts` are no longer generated and were deleted.
- `crates/runner`: the pool tick test runs on paused time (`tokio` `test-util` in dev-dependencies). The root-only test `a_daemon_of_the_run_user_is_dead_before_the_push_token_is_used` now hands its origin to the run user (`give_to`): not run here, no root.
- Tests of other slices changed because the wiring changed what they saw: `tests/wiring.rs` (worker test no longer looks for the dropped warning), `tests/worker_jobs.rs` (all twelve schedules run; `check-readiness` at 08:00), `tests/attachments.rs` (pool-of-2 test), `tests/common/mod.rs` (`Seams.connector`).
