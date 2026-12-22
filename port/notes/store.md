# Port notes: store

Slice: `crates/server/src/store/` (records, events, runs, memory, changes) and `crates/server/src/runs/leases.rs`.
TypeScript: `core/record/store.ts`, `core/run/store.ts`, `core/run/leases.ts`, `core/memory-documents.ts`,
`app/api/changes/route.ts`, `claimNext` of `jobs/runner/index.ts`.

## Defects

Ported as they are.

- `runs/leases.rs` `enqueue`: when the live run ends between the insert and the read of the live run, the caller gets `RecordNotFound` for a record that exists (run-jobs-runner 9.2). Fix: call it under the record lock, or try the insert a second time.
- `runs/leases.rs` `authorize`, `heartbeat`, `release`: the lease time is not checked, so a run past its lease still submits and extends until `expire` ends it (run-jobs-runner 9.2). Fix: refuse a token whose `lease_expires_at` is before `now`.
- `runs/leases.rs` `claim`: `model` comes from the agent session only, so a run of the Runner never has its model on the row (run-jobs-runner 9.2). Fix: let the Runner pass the model it chose.
- `runs/leases.rs` `claim_for_runner`: `leased_by` is `runner-<role>` for every worker process, so the runs of a dead worker cannot be told apart and wait for the expiry (run-jobs-runner 9.2). Fix: name the process (`runner-<host>-<pid>`) and release its runs at start.
- `store/memory.rs` `read_document`, `document_versions`: a Product document is found by the Product id alone; only `save_document` checks that the Product belongs to the Workspace. Fix: add `workspace_id` to the read.

## Dropped

- `hasQueuedRun`, `runAgentTask`, `workNext` of `jobs/runner/index.ts`: glue of the Payload job queue (run-jobs-runner 7, high). `bauherr_runner::run_once` claims directly.
- `rowSchema`, `eventRowSchema`, `idRowSchema`, `runRowSchema`: zod coercion of driver rows; `FromRow` reads typed columns.

## Reduce later

- `ClaimInput.executor` is optional (`None` takes any Product): only tests pass `None` (medium).
- `claim` passes over a record at stage `done`: left from the removed Learn step (medium).
- `PatchInput.writes` and `FieldNotWritable`: with the typed `RecordPatch` the list only catches a caller that sets a field it did not declare (medium).
- `hash_of` is public for the tests and the MCP tools only (low).
- `release`, `release_live`, `finish_run`: three near-identical status updates (low).
- `Run.steps`, `Run.context`, `Run.criteria_checks` are raw JSON, and `RunStatus`, `RunError`, `MAX_STEPS` live in the server, until `bauherr_core::runs` has the types of `core/run/{schema,steps,errors}.ts`.
- `DocumentScope`, `DocumentReason`, `MemoryError`, `DOCUMENT_MAX_LINES` live in `store/memory.rs` until `bauherr_core::retro` has `core/memory.ts`.
- `store::words!` repeats the crate-private `words!` of `bauherr-core`: export that one and drop the copy.

## Deviations from the TypeScript

- Stage, actor, waiting-on and run status are enums: a value outside the list does not compile, so the tests "refuse a value outside the enumeration" and "an unknown actor" have no Rust twin.
- `append_event` is one statement (insert and the `records.pr` update in one CTE); the TypeScript ran two.
- A stored event that does not parse is `CorruptRecord` with the sentence `Event {id} of record {record} does not parse at {path}: {message}: repair the stored data.`; a stored card that does not parse is `Record {id} does not parse at card: ...`. The TypeScript threw the bare zod error.
- An invalid event handed to `append_event` is `StoreError::Event` (the `EventError` of the kernel).
- `set_rank` refuses NaN and infinity with `InvalidPatch` (`The rank of record {id} is not a number: send a finite number.`); zod refused them without a sentence.
- `StoredCard` is the kernel `Card` plus `seq`; `raised(held, card, seq)` is the seq rule of `engine.ts` (`raised`), compared by value, not by JSON text.
- `Enqueued::{Created, Existing}` replaces `{run, created}`; `Finish::{Submitted(result), Failed(error)}` replaces `{status, result?, error?}`.
- `add_cost` and `Run.cost_micro_usd` are integer micro-USD (schema.md).
- `heartbeat` takes the step as it is stored (with `at`): `stepOf` belongs to `bauherr_core::runs`.
- `claim` compares `products.executor` without `coalesce`: the column is `NOT NULL` now.
- `save_document` takes the `Person`, not `Who`: `Who.workspace` was never read (kernel 7, medium).
- `select_document_parts` reads the three documents in one statement and takes `parts_for` (the section rule of `core/memory-sections.ts`, another slice) as a function.
- The three `whereOf` branches of the memory documents are one static statement.
- `changes` answers `ChangesView`; `requested` reads the `tables` query. The route, its 401 and 400 answers are `api::changes`.
- `StoreError` is the error of the store functions and has no `From` into `ApiError`: a handler maps it by variant (the refusals show their sentence or answer 404, as `document-actions.ts` and `REFUSED` of `core/refine/turn.ts` did; only `Db`, `NoRandom` and `CorruptRecord` are `Internal`).
- `Claimed.token` is a `config::Secret`: `Debug` of a claim does not print it.
- `claim_for_runner` reads the role as a word of `Role`: an unknown one is a decode error, as `waiting.parse` threw.

## How the races are tested

The TypeScript tests start several promises at once. Here that did not interleave (the pool opens connections one after
the other, each task finished before the next had one), and the tests passed with the guards removed. The race tests
therefore hold one side in an open transaction, wait until the other side is blocked on its lock (`until_blocked`), and
then commit or roll back: version conflict, second live run, second create, claim next to an unfinished claim, and the
record lock. The twin of 'never hands the same run to concurrent claims' is kept under the name
`claims_at_the_same_time_never_hand_out_a_run_twice`: it only checks that no run goes out twice and does not pin the lock. Each was checked by removing its guard (`version = $3`, the early version check, `FOR UPDATE OF s SKIP
LOCKED`) and seeing the test fail.
