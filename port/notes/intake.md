# Port notes: intake (server)

Slice: `crates/server/src/intake/` (`core/intake/{candidates,enter,held,pacing,timing,facts-store,connected}.ts`, the SQL of `adopt.ts`, `jobs/intake.ts`). Pure rules stay in `bauherr_core::intake` (see `core-intake-requests.md`).

## Public API

- `start_refusal(&mut PgConnection, &StoredRecord, Stage) -> sqlx::Result<Option<String>>` and `parked_near(&mut PgConnection, record_id) -> sqlx::Result<Vec<i64>>`: the bodies of `engine::Outside::start_refusal` / `parked_near`.
- `enter_issues(&PgPool, &Engine, now) -> Result<Vec<i64>>`: adoptions first, then classified issues; only sources with `imported_at`. `after_stored(&PgPool, &Engine, &dyn mirror::Engine, now, &[item ids])`: `enter_issues` then `react_to_items`; the body of `Neighbours::after_stored` (the `source` argument is not needed).
- `sweep(&Sweep { pool, engine, reactions, writer: Option<&ForgeWriter> }, now) -> Result<usize>`: `enter_issues`, `react_to_open_records`, `remind_reporters`, `resume_parked`, `Engine::send_held`; returns how many Tickets entered. Errors stop the sweep (TypeScript: retries 0).
- `remind_reporters(pool, engine, Option<&ForgeWriter>, now)`, `resume_parked(pool, engine)`.
- Reads: `classified_in(conn, &ClassifyFilter)` / `classified_all(conn, now)` (`Classified` gained `workspace`), `held_items(conn, product, now)`, `load_adoptions(conn, workspace?, product?) -> Vec<Adoptable>` (`.len()` is the count `views/first_look.rs` computes), `load_intake_facts(conn, &StoredRecord)`, `mark_connected(db, product, now)`.

## Defects

- `core/intake/enter.ts`: `advance` runs after the creating transaction; a crash in between leaves a Ticket nobody advances until `reactToOpenRecords` reaches it. Ported (the sweep order keeps that net).
- `core/intake/timing.ts`: the reminder is posted after its event is recorded and a failed post is dropped; the reporter may never see it. Ported. Suggested fix: record `forge.write.failed` and retry on the next sweep.
- `core/intake/pacing.ts`: the slot count reads outside the record lock; two Briefs started at once can both pass at limit - 1. Ported.
- `core/intake/candidates.ts`: the budget counts `data.source.external` records of the last 24 h by reporter login, so a record entered through the `bauherr:intake` label by another login with the same name shares the count. Ported.

## Dropped

Nothing.

## Reduce later

- `held_items` is a filter over `classified_*`; the board could take the held list from its own `classified_in` call.
- `load_adoptions` and the candidate load repeat the same joins.

## Deviations

- `start_refusal`/`parked_near` answer `sqlx::Result` (the `Outside` signature). `resume_parked` takes no `near`: the near case is `parked_near`, which the engine calls itself after a decision.
- `load_adoptions` takes a workspace filter too (`views/first_look.rs` needs it) and returns pull request and issue together in `Adoptable { workspace, product, imported, candidate }`.
- Limits are `NOT NULL` columns in the new schema, so the `?? 5`, `?? 7`, `?? 21` fallbacks are the column defaults; `pacing_refusal` still takes an `Option`.
- The linked issue's `created_at` in the adoption SQL is `coalesce(forge_created_at, created_at)` like the other loads.
- The sweep takes the `ForgeWriter` as a parameter (only `forge_io::writer` constructs one); without a writer a reminder is recorded and nothing is posted.
- `mirror::Engine` (config, advance, write status) still has no real implementation; the sweep and `after_stored` take it as `&dyn`.

## Tests

`tests/intake_{enter,adopt,pacing,timing,sweep}.rs` with `tests/intake_support`: fake forge Workspace, mirror rows by SQL, fixed clock; events are re-dated to the fixed clock where a test measures days. 35 tests: enter and skip reasons, outside label and budget (per author, 24 h window), backlog and external flags, import gate, factory-asked issues, classify order, adoption rules, oldest pull request wins, five backlog slots and the parked sixth, product limit, shown card takes a slot, resume lowest rank, reminders at 7 and 21 days, next round, product settings, observing product, failed post, facts, connected once, sweep, `after_stored`.

## Needs

- `engine::Outside` impl: `start_refusal` -> `intake::start_refusal(conn, stored, stage)`, `parked_near` -> `intake::parked_near(conn, record_id)`.
- `mirror::Neighbours::after_stored` -> `intake::after_stored(pool, engine, reactions, now, items)`.
- `jobs/handlers.rs`: register `intake-sweep` calling `intake::sweep`.
- `views/classified.rs`, the adoptable SQL of `views/first_look.rs` and `load_intake_facts` of `views/borrowed.rs` can be replaced by the intake functions and deleted.
- Product handlers call `intake::mark_connected` on the first repository connect.
