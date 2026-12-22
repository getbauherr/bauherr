# spine notes

Slice, step 1 of 2: `crates/server/src/forge_io/writer/` (`core/forge/{writer,write-session,write-store,relation-writes,release-writes,branch-update,merge-pending,merge-refusal,stack}.ts`), `crates/server/src/relations/` (`core/relations/{store,relate,sync,forge-link,keep,blockers,parts,proposal}.ts`), the `Merge` behind `state::Merge`.

## Defects

- `core/forge/write-session.ts`: a write is event, forge call, event, Mirror write, each its own statement. A crash after the forge call leaves `forge.write.started` without an end and the Mirror stale until the next sync. Ported. Suggested fix: reconcile started-without-end on start.
- `core/forge/merge-pending.ts`, `core/relations/forge-link.ts`: the read-again after a 5xx is tied to `GithubError`; a GitLab 5xx on a merge or a link is passed on unread. Ported (`connections.kind`). Suggested fix: decide per forge error class, not per forge.
- GitLab's own "still merging" answer (`ForgeError::MergePending`) was a plain error in TypeScript, so the Ship run failed where a GitHub pending merge waits. Ported: `Merge` answers it as `MergeError::NotReady`. Suggested fix: answer `Forge(MergePending)` and let it wait.
- `core/relations/keep.ts`: an error that is no refusal (forge 4xx, database) is swallowed; the kept relation is not written and nothing tries it again. A forge answer inside a started write leaves the writer's own `forge.write.failed`; an error before the write starts (database, forge client) leaves no trace. Ported. Suggested fix: return the error for anything that is not a refusal, and write the relation again after a hold.
- `core/relations/proposal.ts`: a proposed ticket that is not mirrored passes the check, and so does everything when the record's own issue is not mirrored; `keep.ts` refuses it only after approval. Ported.
- `core/relations/store.ts` `deleteEdge`, `edgesOfItem`: scoped by item id only, not by Workspace (ids are global). Ported.
- `core/relations/rules.ts` sentence "#1 cannot blocks itself." Ported with the core.
- `core/forge/write-store.ts` `findIssueByReference`: matches the reference at the end of the body by `LIKE`; a body that was edited after the reference is not found and a second issue is filed. Ported.

## Dropped

- `openBlockers`, `isBlocked` (`relations/store.ts`): no caller outside tests (spec: high).
- The `types` parameter of the relation functions and the "relation type added to the list (c6)" tests: the set is closed (three keys, database CHECK).
- `relations/forge-ops.ts`: one caller, inlined into `forge_link.rs` (spec: high).
- `openIssues`, `SeriesIssue`, `linkSeries` (`forge/writer.ts`, `forge/relation-writes.ts`): no caller outside the writer and its test. The spec (forge-mirror 9.19) keeps them only if #624 is ported, and DECISIONS builds nothing of #624.
- `addRelation`, `removeRelation` of `relations/relate.ts` (store only, no forge): called by tests only; the UI and `keep.ts` use the writer's.
- The `error.name` fallback for an empty message in `keep.ts`: every refusal carries a sentence.
- The zod row schemas of `write-store.ts`: `FromRow` structs.

## Reduce later

- `draft_release`, `publish_release`, `start_deploy`: pass-throughs plus the observing check.
- `post_question` is `comment_on_issue` with events; `comment_on_ticket` differs by its marker only.
- `WriteError::Connect(ApiError)`: only because `Forges::forge` answers `ApiError`.

## Deviations from the TypeScript

- Limits live in the writer. A held Connection is refused before any event (`WriteError::Held`), and a rate-limit or outage answer sets the hold on the row's own Connection (`session.rs` `connect`, `noted`). TypeScript did both in `effects.ts`/the engine through `connectionOfRecord`. Order of refusals: target, observing, kind, hold.
- `create_kept` counts `WriteError::Held` as a refusal: the kept relation leaves `forge.write.failed` with the hold's sentence. TypeScript had no hold check in the writer and tried the write during a hold.
- Mirror writes that belong to the mirror module go through `MirrorStore` (`upsert_issue`, `upsert_pull`, `upsert_comment`); the writer's own column updates (labels, state, head, status comment) are in `writer/store.rs`.
- `ForgeWriter` has private fields; `writer_for(pool, forges, clock, mirror)` is the only constructor and is `pub(crate)`. `Engine::new` takes the `MirrorStore` and builds its writer through it. Tests outside the crate use `test_writer`, which exists only with the `fake-forge` feature. `relations::forge_link` is `pub(crate)`: a link is written through the writer only. Sessions are opened inside, per record (`Target`) or per Product (`ProductTarget`); nothing else calls `Forges::forge` for a write.
- `impl Merge for ForgeWriter`. `MergeError` has two variants, so: pending merge and a held Connection are `Forge(MergePending)`; a moved head is `Forge(MergeRefused { reason: "head moved" })`; any other forge answer is `Forge(e)` unchanged; unmirrored pull request, observing Product, wrong kind are `NotReady(sentence)`.
- `is_fixable_refusal` takes `&MergeError`; the regex is a substring list plus a word-bounded "behind", read on the message and on `MergeRefused.reason`.
- `sync_forge_link` and `settle_merge` take the `ForgeKind` instead of testing the error class.
- `relations::proposal::refused_relations` is the SQL half of `proposal.ts`; it lives here because the rule half is in the core.
- `relations/sync.ts` does not call the engine: no advance step is taken.

## How it is tested

Fake forge (`fail`, `calls`), fixed clock, `TestMirror` in `tests/writer_support`. `writer*.rs` 33 tests, `relations*.rs` 14 tests; every query of the slice runs in at least one `#[sqlx::test]`. The test files of the slice need the `fake-forge` feature (`--all-features` or `--features fake-forge`); without it they compile to nothing.

# spine notes, step 2 of 2: the engine

`crates/server/src/engine/` (`core/{engine,decide,submit,effects,deferred,ask,stop,archive,gate-facts}.ts`, the stores of `core/auto-accept.ts` and `core/answers.ts`, `jobs/engine-deps.ts`, `lean.ts`).

## Defects

- `core/deferred.ts`: sending the drafts of a Product that still observes defers every draft again, so each is posted twice once the Product is switched on. Ported (`engine_effects.rs` keeps the observing call in its own test). Suggested fix: skip a Product that observes.
- `core/decide.ts` `discarded`: `discard` on a `question:parked` card closes the ticket without the forge close (`question:parked` is not in `DISCARDING`). Ported.
- `core/decide.ts` `passIfSettled`: folds without the Product's fold options and logs `verify.passed` with the run id `dropped-criteria`, which is no run. Ported.
- `core/decide.ts`: the follow-ups of a decision (advance, kept relations, effects, resume parked) are separate steps after the commit; a crash between them leaves the decision without its follow-up, and kept relations are written after the advance that reads the blockers. Ported.
- `core/archive.ts` `restore`: the issue is reopened before `ticket.restored` is logged; a failed append leaves it open on the forge and closed here. Ported.
- `core/engine.ts`: an unfixable merge refusal is logged as `run.failed` with the run id `merge`. Ported.
- `core/submit.ts` `expireRuns`: a crash between the commit and the advance leaves a ticket with `run.expired` and no next step until something else advances it. Ported; see Deviations for why the advance is outside. Suggested fix: let the sweep also advance records that wait on agents without a live run.
- `core/decide.ts` `keptRelations`/`keepOnly`: every decision that does not approve a Brief answers an empty kept list, and `kept.length !== relations.length` then writes it. A `request-changes`, a `retry` or an `accept` on a record with proposed relations empties them and raises the record version. Ported (`engine_decide.rs` pins it). Suggested fix: write the kept relations only when approving.

## Dropped

- `jobs/engine-deps.ts` as a builder: `Engine::new(&AppState, mirror, outside)` is the whole wiring; the injectable `config` and `modules` of `AdvanceDeps` had one value each.
- `storeAnswers` as a function: one caller; the mapping is the core's `with_answers`, the patch is in `decide.rs`.
- `closedByAdoptedPull` as a function: one caller, a Mirror lookup inlined into `archive.rs`.

## Reduce later

- `already_deferred` (`effects.rs`) repeats in Rust the rule the SQL of `deferred.rs` has (`NOT EXISTS` on a later sent event).
- `write_status` reads the events again although its callers have them.
- `Engine::send_held`: `send_deferred` per Product with a lifted hold; one schedule calls it.
- `pack::{retro_skill, request_skill}`: one caller each outside the slice.

## Deviations from the TypeScript

- Lock. `advance` takes `db::with_record_lock` as a mutex only: its statements go through the pool one at a time, never on the lock's connection. Reason: the writer writes `records` and events on its own pool connection, a transaction that held those rows across the forge call would wait on itself, and a recorded forge effect has to be durable at once. An advance holds one connection for the lock and uses at most one more for a statement; no forge or model call holds a second. Between two steps the advance asks the lock's connection for an answer (`still_held`): when that session is gone the lock is gone, and the advance stops with the error instead of going on unguarded. A step that is under way when the session dies still ends.
- Slots. Every call that takes the record lock first takes one of `(pool max - 1) / 2` slots (at least one) of its `Engine` (`Core::locked`). A slot holder uses at most two connections, so one connection of the pool always stays free and a waiter holds none. TypeScript held no connection between statements and needed no bound.
- Detached calls. Every public method of `Engine` runs its work on its own task (`tokio::spawn`) and waits for it. A caller that is dropped (a client that hung up, a timeout) no longer cuts the work off between the commit and its follow-ups or between a merge and `ship.merged`. Node ran a server action to its end without this. A task that ends without an answer is `EngineError::Interrupted`. `decide`, `submit`, `ask_owner`, `park_on_need`, `stop_run`, `restart_run`, `archive`, `discard`, `restore`, `fail_run` write on the lock's transaction, commit, then advance.
- The cascade (tickets blocked by this one, stacked on it, waiting epics) runs after the lock is released, as a stack, not as recursion under the lock.
- `expire_runs` expires and appends `run.expired` in one transaction, then advances each record. The advance cannot be inside: it takes the record lock and talks to the forge. An advance that fails is logged and the other records still get theirs; the first error is returned after the loop. TypeScript stopped at the first error.
- `restore` reads the adopted pull request from the Mirror with `kind = 'pr'`. TypeScript (`loadItem`) took the row with that number whatever its kind, so a closed GitLab issue that shares the number of the merge request could refuse the restore.
- `Outside` (`engine/mod.rs`) is the boundary to slices that are not ported: `start_refusal` and `parked_near` (intake pacing), `checks_state` (mirror react), `mockup_screens` and `send_back_history` (views). Every method has a default that changes nothing; `Unwired` is that default.
- The lifecycle config is read from the Product row per advance (`lifecycle_config`), the stage modules are the core's.
- The database half of the Brief check (unknown and refused relations, missing mockup) is `engine/check.rs`; the rule half is the core's `brief_problems`.
- `release_run` releases the run and appends its event in one transaction.
- `Decision.drop_relations` and `.criteria` are lists, empty where TypeScript had `undefined`.
- `merge_failure` holds the ticket (`Merge will be retried: …`) for forge errors only; `NotReady` is a refusal the builder can fix or the owner is asked about.

## How it is tested

Real stage modules, fake forge, fixed clock, `tests/engine_support` (`Rig`). `engine*.rs`, 71 tests in 9 files: `engine` 8, `engine_accept` 4, `engine_config` 3, `engine_decide` 11, `engine_effects` 13, `engine_merge` 5, `engine_owner` 8, `engine_steps` 5, `engine_submit` 14. `engine_steps` holds the races: two advances on one record, more calls than pool connections (a pool of 3), a lock whose session was ended, a caller that stops waiting. Every query of the engine runs in at least one `#[sqlx::test]`. No scripted model: the engine calls none.

## Needs outside the slice

- `config`: `DATABASE_POOL_MAX` below 2 leaves the engine unable to advance (one connection for the lock, one for a statement); refuse it at start.
- Callers (API, MCP, jobs): do not hold a pool connection or a transaction while waiting for an engine call, and do not call the engine from inside an `Outside` method: with one slot that waits on itself.
- `mirror`: the real `MirrorStore` (`upsert_issue`, `upsert_pull`, `upsert_comment`); `Outside::checks_state`.
- `intake`: `Outside::start_refusal` and `parked_near` (pacing). `views`: `Outside::mockup_screens` and `send_back_history`.
- The wiring (inside the crate): one `Engine` per process, built once; `state.merge` is `Arc::new(writer_for(pool, forges, clock, mirror))`, built before the `AppState`.
