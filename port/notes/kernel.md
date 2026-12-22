# Port notes: kernel

Slice: the pure lifecycle core in `crates/core` (events, state, fold, lifecycle, decisions,
fingerprint, limits, record, stages). No IO, no clock, no database.

## Defects

Ported as they are.

- A `discard` on the ask `question:parked` closes the Ticket but issues no forge close or comment: `question:parked` is missing from `DISCARDING` (kernel spec 9.4).
- A refused merge is stored as `run.failed` with stage `ship` and the made-up run id `merge`; the fold counts it as a failed run and sets `merge_refused` (kernel spec 9.10).

## Dropped

- `QUESTION_REASONS`, `QuestionReason` (decisions.ts): no use outside the file.
- The re-exports of `fold` and the state types through `lifecycle.ts` and `fold.ts`: callers import `fold`, `state`, `lifecycle` directly.
- `DeployCheck`, `DeployWait` types of deploy.ts: left to the mirror slice; the kernel keeps the pure rules (`names_of`, `starts_deploy_wait`, `commit_checks_url`, `deploy_overdue`).

## Reduce later

- Retired production events (`production.approved`, `production.held`, ask reason `production`): still parse and are skipped by the fold. Drop from the enum once the import strips them.
- `Actor::Reporter`: no producer in the kernel.
- `RETRY_BRIEF`: a named constant used by one table row.
- `PatchBy.run_id`: never read by the guard.
- `feature` read as `change` in the record type: drop once the import normalises stored records.
- `record/diff.rs`: used by the UI only; the spec suggests moving it to the SPA.
- `is_early_blocked` is public only for its test.
- The fold clones the state once per event (the reducers take `&State` and build a new one, as in TypeScript). Fine for logs of a few hundred events; take the state by value if it ever shows up.
- `decisions::table` builds the entries of one ask on every call (boxed closures). A static table of data would do.
- `Config.deploy_names`, `Config.deploy_wait_minutes`: not read by the kernel, carried for the mirror and the engine.

## Deviations from the TypeScript

- Text lengths count Unicode code points, as zod 4 does (checked against zod 4.6.7 with astral characters), not UTF-16 units as the task text says. UTF-16 is used only where the TypeScript uses `.length` or `.slice` directly: `OWN_ANSWER_MAX` and the 200-unit cut of a brief failure.
- `utf16_prefix` never cuts a surrogate pair in half; the TypeScript `slice` can leave a lone surrogate.
- The "Unrecognized key(s)" sentence lists the keys sorted, zod lists them in input order (serde_json keeps maps sorted without `preserve_order`). The same holds for the unknown ids in `answers_problem`.
- `Step::Merge` stands for `{kind: 'effect', effect: 'merge'}`; there is no other effect step.
- `problemsOf` is no separate function: its "closest branch" rule for the build result union is part of `stages::parse_result`.
- `Card.card` is the enum `CardKind`, not a free string.
- `deploySince(events)` became the predicate `starts_deploy_wait(event)`; the caller picks the last matching stored event and its time. `deploy_overdue` takes typed instants.
- `Config.required_check_names` is a `Vec`, the TypeScript has a `Set`.
- `dropped_of(choice, criteria, record)` takes its three inputs, not the decision object; `asked_of`, `entry_for`, `events_of`, `discard_effects` are the pure parts of decide.ts so that the engine only adds locking and storing.
- The screenshot pair rules (`pairs.ts`) live in `lifecycle/pairs.rs`, not in the server's attachments module as `port/design/modules.md` says: the gate needs them and the gate is pure.
- `state_table_problems` and `brief_problems` live in `stages/check.rs`. The parts of the brief check that read the database (unknown relation targets, refused relations, the stored mockup) come in as arguments.
- `stages::apply` takes the texts it cannot build itself through the trait `Texts` (questions comment, review text).
- Whole numbers are `i64`. A JSON number that is whole but written as a float (`3.0`) is taken as the integer, as in JavaScript.
- `check_writes` names the refused fields in the order of the record fields, the TypeScript in the order of the patch keys. The sentence differs only when two or more fields are refused; `RecordPatch` is a typed struct without a key order.
- `conflict_note` (`core/conflict-note.ts`) lives in `fold.rs`, because the fold writes it into the conflict hold. `port/design/modules.md` gives the file to `text/status.rs` (forge-mirror): that slice re-uses `fold::conflict_note` and does not port the text again.
- `result_gate(open_parts, auto)` is the pure rule of `gateResult` (open parts first, then auto-accept, else the owner is asked). Loading the open parts and the auto-accept facts and storing the acceptance stay with the engine; `auto` is not read while a part is open, so the engine may load it late as the TypeScript does.
- The parts of the record and the stage results have no derived `Deserialize`. A part with a reader of its own (`Criterion`, `Finding`, `Decision`, `Risk`, `RecordSource`, `VerifyBy`, `DroppedCriterion`, `ProposedRelation`, `DecisionOption`, `StateRow`, `ResultSummary`) deserializes through that reader with every rule of the schema; a stage result is read only by `stages::parse_result`. TypeScript can cast an unchecked object to these types, Rust cannot: the gate tests put the blank evidence pointer of the TypeScript tests on the typed value after reading.
- `ModuleKey::result_schema()` returns the frozen zod export (`stages/schemas/*.json`), not a schema derived with `schemars`: the results are read by the hand-written reader, so a derived schema would be a second description too. The test `result_schema.rs` ties the two: it walks each schema and probes every limit on both sides, every word list, pattern, required key, default, kind and the unknown-key rule against `parse_result` on full sample results, and fails when a part of a schema is not reached. After the TypeScript is gone the JSON files are edited by hand together with the reader.

## Needs outside the slice

- `serde_json` must read floats exactly as JavaScript does, which needs the feature `float_roundtrip` (the default parser is up to one ULP off for ordinary 16 and 17 digit literals such as `1258.7524670246057`, and reads `0.9999999999999999` as `1`). `crates/core/Cargo.toml` turns it on, which covers every build that links `bauherr-core`. `crates/forge` and `crates/runner` do not link it: set `serde_json = { version = "1.0.157", features = ["float_roundtrip"] }` in the root `[workspace.dependencies]` so that they read the same numbers when built alone.

## How the tests were made

`crates/core/tests/kernel/vectors/*.json` are recordings. An instrumented copy of the TypeScript
kernel wrapped every pure function and logged arguments and result (or the thrown error) while the
real bun tests ran (events, fold, gate, next, next-owner, next-review, next-deploy,
auto-accept-rules, deploy, back-to-brief, adopted-path, pull-conflict, verify-gate, schema,
record-diff, fewer-rounds, modules, accepted-done). A second script added edge cases, the whole
decision table with the events of every answer, and the digests of 400 random event logs made by
the seeded generator that `machine.rs` repeats. The Rust tests replay 1063 recorded calls and 800
digests. The capture scripts were throwaway and are not in the repository; the JSON schemas in
`crates/core/src/stages/schemas/` come from `z.toJSONSchema(resultSchema, {io: 'input'})`.

Floats are pinned as text, not through the vector files: both sides of a vector comparison are read
by the same JSON parser, so a misread float would compare equal. The fingerprint and record tests
read literals such as `0.9999999999999999` and `1258.7524670246057` from JSON text and compare with
the digest and the text the TypeScript gives.
