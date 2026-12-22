# Slice connect: notes

Joins the engine, the Mirror, the forge writer and the worker into one running system.

Code: `crates/server/src/state.rs`, `mirror/{live,own_writes}.rs`, `engine/{for_mirror,outside}.rs`, `api/{hooks,shell,mod}.rs`, `jobs/handlers.rs`.
Tests: `crates/server/tests/{connect,connect_seams,connect_pool,mirror_engine}.rs`.

## What exists

- `AppState.engine`: the one `engine::Engine` of the process. `AppState.merge` is the forge writer (`mergeVia` of `jobs/engine-deps.ts`).
- `AppState::live(config, pool)` refuses a pool of fewer than 2 connections (`DATABASE_POOL_MAX`): a Ticket advances on two.
- `AppState::with(config, keys, pool, Seams { clock, forges, llm, merge })` builds the state from its outside parts; `merge: None` takes the forge writer. `Engine::over(pool, clock, forges, merge, mirror, outside)` builds the engine from parts, `Engine::new(&AppState, ..)` stays for the tests that bring their own.
- `mirror::OwnWrites`: `forge_io::writer::MirrorStore` on `mirror::store`: what Bauherr wrote is stored as a sync stores it.
- `mirror::LiveNeighbours`: relations through `relations::sync::sync_relations`, after a store `react_to_items` with the engine. Two fields are `None` until their slice lands: `enter_issues` (intake) and `save_risk_suggestions` (readiness).
- `impl mirror::Engine for engine::Engine` (`config_for`, `advance`, `write_status`, `slot`). A reaction waits for one of the engine's slots before it takes the record lock, as every engine call does: while it waits for a Ticket that advances it holds no pool connection. Without that, a pool of 2 left the advance without a connection for its next statement until `DATABASE_POOL_TIMEOUT_MS` (`connect_pool.rs`).
- `engine::Wired`: the live `Outside`. `checks_state` is the Mirror's rule, `mockup_screens` and `send_back_history` read the views. `start_refusal` and `parked_near` keep the defaults until intake pacing lands.
- Handlers `expire-runs`, `sync-mirror` and the job `mirror-item` in `Handlers::standard()`. Still open: `intake-sweep`, `check-readiness`, `advance-releases`.
- `POST /api/hooks/{connection}`: open route, 413 over 5 MiB, 401 for an id that is no whole number from 1, else the status of `mirror::hooks::receive`.
- `schedules.first_started_at`: set by the first start and never again; `last_finished_at` stays NULL until a completion; a schedule is stale by `coalesce(last_finished_at, first_started_at)`.
- `api::shell::ViewsSidebar` counts `/api/me` from `views::owner::waiting_on_owner` and `views::holds::no_agent_connected`. `Me`, `WorkspaceRef`, `NoAgentHold` are exported to `web/src/api/generated/`.
- `TestApp`: `state.engine` is the joined engine over the fake forge and the Mirror. `TestApp::with_forge(pool, options)`, `TestApp::merging(pool)`.

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `mirror/sync.rs#refresh_item` (TS `refreshItem`) | A delivery for a pull request stores it without asking whether it still merges: a conflict is seen by the next `sync-mirror`, up to a minute later | Check mergeability in the refresh of a pull request of a Ticket in Verify or Ship |
| `mirror/live.rs#after_stored` (TS `afterSync`) | A failure of the reactions of one Ticket ends the pass for the Tickets after it | React per Ticket and collect the failures |

Seen while testing, not checked against every TypeScript path: when a blocker without a Ticket is closed on the forge, nothing advances the Ticket it blocked (`blocked_by_record` starts from a Ticket, `records_of_items` finds only the Ticket of the issue itself). In `core/engine.ts` and `core/relations/blockers.ts` no other caller was found.

## Dropped

- `state::MergeNotWired`, `api::shell::EmptySidebar`, `api::shell::StageQueue` (the same shape as `views::holds::StageQueued`): placeholders the wiring left for this slice.
- `readBounded` of the hook route: `DefaultBodyLimit` of axum reads at most `MAX_BODY_BYTES` and answers 413.

## Reduce later

- `Engine::new(&AppState, mirror, outside)`: only tests call it once every engine test builds its engine through `TestApp`.
- `TestApp.merge` (`RecordingMerge`) next to `TestApp::merging`: one of them once the ship tests moved to the forge writer.
- `mirror_support::RecordingNeighbours` and `RecordingEngine`: the pure Mirror tests could run on `LiveNeighbours` with an observing Product.

## Deviations

- `TestApp::new` keeps the recording merge as `state.merge`; only `TestApp::merging` merges through the forge writer. 71 engine tests and the slices in flight read `app.merge.merged()` and `refuse()`. `AppState::live` always takes the writer.
- The hook route parses the Connection with `str::parse::<i64>`. TypeScript took `Number()`, which also read `1e2`, `0x10` or ` 7 `; those now answer 401.
- A body the route cannot read answers the status of the rejection (413 for the limit), not always 413.
- `NoAgentHold` carries `kind` as a field with the constructor `NoAgentHold::new`: ts-rs writes the type name as the value of a serde tag, which would have been `"NoAgentHold"`. The JSON is unchanged.
- `Me.role` is typed inline (`"admin" | "bauherr" | "product-owner"`): a generated `Role` is the lifecycle role already.
- The engine-bound Mirror tests set the Product to observing, as the TypeScript harness ran without a forge writer.

## Files of other slices changed

| File | Change |
|---|---|
| `jobs/schedule.rs` (wiring) | `start_schedule` and `stale_schedules` use `first_started_at` |
| `engine/calls.rs` (spine) | `Engine::over`; field `core` is `pub(super)` |
| `engine/mod.rs` (spine) | `mod for_mirror; mod outside; pub use outside::Wired` |
| `mirror/mod.rs` (mirror) | `pub mod live; pub mod own_writes;` and their re-exports |
| `mirror/react_run.rs` (mirror) | `Engine::slot`; `react_locked` holds it around the record lock |
| `tests/mirror_support/mod.rs` (mirror) | the harness shares the fake forge of its `TestApp`; `Mirror::sync_live` |
| `tests/{wiring,worker_jobs,jobs,shell}.rs` (wiring) | the placeholders are gone, the open handlers are three, `first_started_at` |

## Needs from other slices

- Intake: set `enter_issues: Some(..)` in `LiveNeighbours::new` of `mirror/live.rs` (TS `enterIssues` of `jobs/intake.ts`).
- Intake: implement `start_refusal` and `parked_near` in `impl Outside for Wired` of `engine/outside.rs` (TS `pacing`).
- Readiness: set `save_risk_suggestions: Some(..)` in `LiveNeighbours::new` of `mirror/live.rs`.
- Intake, readiness, releases: register `intake-sweep`, `check-readiness`, `advance-releases` in `Handlers::standard()` of `jobs/handlers.rs`.
- Web: `web/src/api/types/pages.ts` can take `Me` from `../generated/Me`.
- Attachments: `attachments/store.rs` takes `db::with_record_lock` on a pool connection outside the engine's slots. Read, not reproduced: on a pool of 2 an upload for a Ticket that advances waits for the lock with the second connection, and the advance fails after the pool timeout. Take a slot first (an `Engine` method like `mirror::Engine::slot`), or read the pending upload under a row lock instead.
