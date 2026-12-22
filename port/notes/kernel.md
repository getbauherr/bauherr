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
- serde_json reads a number literal with more than 17 digits up to one ULP off unless `float_roundtrip` is on. No kernel value is that large; the fingerprint test builds such a float in code.

## How the tests were made

`crates/core/tests/kernel/vectors/*.json` are recordings. An instrumented copy of the TypeScript
kernel wrapped every pure function and logged arguments and result (or the thrown error) while the
real bun tests ran (events, fold, gate, next, next-owner, next-review, next-deploy,
auto-accept-rules, deploy, back-to-brief, adopted-path, pull-conflict, verify-gate, schema,
record-diff, fewer-rounds, modules, accepted-done). A second script added edge cases, the whole
decision table with the events of every answer, and the digests of 400 random event logs made by
the seeded generator that `machine.rs` repeats. The Rust tests replay 1058 recorded calls and 800
digests. The capture scripts were throwaway and are not in the repository; the JSON schemas in
`crates/core/src/stages/schemas/` come from `z.toJSONSchema(resultSchema, {io: 'input'})`.
