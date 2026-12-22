# Notes: runner-server

The server half of the Runner (`apps/server/src/jobs/runner/{index,deps,plan,proofs}.ts`, caller side): `crates/server/src/runs/runner/`.

## What exists

- `runs::runner::RunnerServer` implements `bauherr_runner::Server`: `claim`, `heartbeat`, `git_token`, `comments`, `proofs`, `submit`, `release`.
- `runs::runner::Parts { engine, mirror, connector, neighbours }` and `RunnerServer::new(&AppState, Parts)`.
- `runs::runner::Neighbours`: the two things other slices own, `pack(&Run) -> Value` (the context pack with `skill` and `resultSchema`, nothing marked delivered) and `hand_over(&Run) -> Vec<Value>` (unseen comments, marked delivered).
- `runs::runner::start(&AppState, Parts) -> io::Result<Pool>`: `bauherr_runner::start_pool` with `config.max_runs`, the queue asked every `POOL_INTERVAL` (5 s).
- `main.rs` `work()`: starts the pool when it has `Parts`, stops it on shutdown after the worker. Today `Parts` is `None` there and a warning says so (see Needs).

Files: `mod.rs` (the trait impl, error mapping, `start`), `work.rs` (what a claimed run gets: files, checkout plan, model, gateway key), `submit.rs` (proof rows, the pull request, result facts, failure).

## Defects (ported as they are)

- `work.rs` `without_facts`: only the top-level `properties` and `required` lose `pr`, `headSha`, `patchId`. The Build schema is an `anyOf`, so its branches keep them and the agent still sees fields it must not fill. Fix: strip in every `anyOf` branch.
- `mod.rs` `claim`: a run whose stage has no module is released, queued again by the engine and claimed again at the next look of the pool (every 5 s, forever). Fix: park the ticket in the engine when the module is missing.
- `mod.rs` `heartbeat` with a step: extends a lease that has already lapsed as long as the run is still claimed (`leases::heartbeat` checks status and token only). Fix: refuse a lapsed lease in `leases::heartbeat`.
- `submit.rs` `store_proofs`: a refused first submit leaves its proof rows; the fix turn inserts them again (spec 3.6b).
- `submit.rs` `failed`: only a failed git command can put the Connection on hold; an agent turn that died of the same outage fails the run, as in TypeScript. Fix: let the Runner say what kind of failure it was.

## Dropped (high confidence)

- `deps.ts` `RunnerDeps` indirection (`beatMs`, `agent`, `access`, `engine()`): the parts are fields of `RunnerServer`.
- `index.ts` job glue (`runner.tick` job, `runOnce`): the pool of `bauherr_runner` asks the queue itself.
- `markRefused` from the Runner path: the engine's `submit` counts the attempt (runner notes, deviation 3).

## Reduce later

- `Neighbours` goes when `runs/tools.rs` and the request comments exist: call them directly.
- `Parts.connector`: `AppState` shows only `dyn Forges`; with the `Connector` in the state the field goes.
- `pull_on` (the pull request already open on the run's branch) is only needed because the Runner sends `sealed` with both submits; it goes if the Runner keeps the number.
- `work.rs` reads record, lifecycle config and events to fold the state; `submit.rs` `pull_of` reads them again. One read when the engine offers the folded state of a record.

## Deviations, each revertable

1. A heartbeat without a step (seal, keep-alive, cost after a turn) refuses a lapsed lease with the sentence of `holdLease` ("The lease of run N is gone: nothing was pushed."). The trait has one `heartbeat`; the seal's hold cannot be told from a keep-alive. A heartbeat with a step behaves as in TypeScript.
2. `claim` looks at the hold of the Connection before preparing the work and releases the run when it is on hold. TypeScript found out at the first forge call. The Rust writer refuses during a hold anyway; this saves the clone.
3. Errors while preparing the work end inside `claim` (lost lease: nothing, hold or missing module: release, anything else: fail with the sentence) and `claim` answers `None`. In TypeScript `workRun` caught them; the Runner crate has no work to hand them to.
4. A second submit after a refusal uses the pull request the first one opened (looked up by `head_ref` in the mirror). TypeScript opened it once before the first submit.
5. A failed git command that did not reach the forge arrives as `submit(Failed)`: the Connection is put on hold and the run released, the answer is still `Verdict::Failed`. TypeScript caught the thrown error in `workRun`.
6. `git_token`, `comments` and `proofs` check the lease first; TypeScript called them in-process without a token.
7. The agent binary is `claude` from the path, the hook binary is the running executable. No pinned path in the config yet.

## Needs from other slices

- `crates/server/src/main.rs` `work()`: `let parts = Some(bauherr_server::runs::runner::Parts { engine, mirror, connector, neighbours });` in place of `None`, once the process has one `Engine`, the real `MirrorStore` and a `Neighbours`.
- `crates/server/src/runs/tools.rs` (with the request comments): `impl runs::runner::Neighbours`, `pack` = `contextPack(deps, run, { deliver: false })` as JSON, `hand_over` = `handOver(record, run)`.
- `crates/server/src/state.rs`: `pub connector: Arc<Connector>` so the worker does not build a second one.
- `crates/server/src/config.rs`: a field for the path of `claude` if it is not on the path of the worker.

## The flaky kill test

`a_process_the_agent_left_in_the_background_is_dead_before_the_push_token_is_used` failed because the code was wrong, not the test. `group::kill_group` sent SIGKILL to the process group and returned once the leader was reaped. A background process of the group is not a child of the Runner, so nothing waited for it: it could still run when `git_token` was asked. Now `kill_group` waits until `/proc` shows no live process of the group (`until_dead`, 2 ms poll, 5 s limit); `uid_pool::kill_all` does the same for the run's uid (root path, not run here).

Proof, 12 loops in parallel, 30 runs of the whole runner suite each (360 runs): before 45 ok, 315 failed (308 times this test, 64 times `a_turn_that_takes_too_long_is_killed_with_everything_it_started`, same cause); after 360 ok. The single test in 64 parallel loops of 5: before 21 of 320 ok, after 320 of 320.

## How it is tested

`crates/server/tests/runner_server.rs` (claim: order, files, checkout plans, start failures), `runner_server_lease.rs` (heartbeat, lost lease, git token, comments, proofs, release), `runner_server_submit.rs` (pull request, facts, correction, failure, held Connection, observing Product). All against the database with the fake forge, the real engine and the real writer; `runner_server_support` scripts only `Neighbours`.
