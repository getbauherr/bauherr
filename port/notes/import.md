# Port notes: import

Slice: `bauherr import --from <old DATABASE_URL>` in `crates/server/src/import/`. Contract: `port/design/schema.md` 5.

## Finding: the seeded `old` database does not pass the strict parsers

The import stops on `old` with this report (2811 failures, nothing written). The integrator decides.

| Count | Type | Problem | Written by |
|---|---|---|---|
| 2806 | record | `data` is only `{type, source}`: `v`, `goal`, `criteria`, `outOfScope`, `risk`, `decisions`, `plan`, `findings`, `handoff`, `result` are missing | `apps/server/scripts/seed-bulk.ts` (raw `INSERT INTO records`), Product `bulk-app` |
| 2 | record | same shape | `apps/server/scripts/seed-e2e.ts`, records 2924 (`switch-alpha`) and 2925 (`switch-beta`) |
| 3 | `verify.changes` | `data` is `{}`: `runId` and `patchId` are missing | `apps/server/scripts/seed-retro.ts` (`[70, 'verify.changes']` without data), events 2385 to 2387 |

Exact sentences: `crates/server/tests/import.rs`, test `the_seed_shortcuts_stop_the_import`.
Every other event (2390) and record (348) of the seed passes. All three shapes are written past `appendEvent` and
`emptyRecord`, so a production database should not hold them; `bauherr import` against a copy of production prints the
same report if it does.
Options: (a) fix the three seed scripts and re-seed `old` (suggested: the parser stays strict); (b) let the import fill a
record that has no `v` from `empty_record` and drop a `verify.changes` without ids. The tests repair a copy of `old`
with the SQL in `crates/server/tests/import_support/mod.rs` (`SEED_SHORTCUTS_IN_THE_STORED_SHAPE`); delete it once the seed is fixed.

## Defects

None ported: the module is new.

## Dropped

Nothing.

## Reduce later

- `checks.sql` repeats the word lists of the `CHECK` constraints in `0001_init.sql` so that a value outside is named
  with table, id and value before anything is written. Without it the same row still stops the import, named by the
  Postgres error.
- The whole module, once production is imported.

## Deviations from `schema.md` 5

- Rows travel as `COPY (SELECT ...) TO STDOUT` into `COPY ... FROM STDIN`, not as `INSERT ... SELECT`: two databases,
  no extension. Every transformation is SQL on the old side, inside one `REPEATABLE READ READ ONLY` transaction.
- A byte-size difference is a note in the printed report, not a log line.
- Skipped beyond the three cases of 5.4, because the row hangs on a Workspace or Product that is gone: an agent session
  with no Workspace of its own and none through its agent key; a Memory version of scope `workspace` without Workspace
  or of scope `product` without Product.
- The Workspace check of 5.4 also covers `conversations` against their record and `agent_sessions` against their agent
  key (5.4 reads `coalesce(own, parent's)` there).
- A reference that 5.4 does not name and that points at a skipped row (`request_drafts.record_id`,
  `proofs.attachment_id`, `conversation_files.message_id`) is not set NULL: the foreign key stops the import and names
  the table.
- A row only a constraint refuses is reported with the Postgres message and the first column of the row. The rest of
  the row is left out, because for `accounts` it holds the password hash.
- Empty target: checked on `workspaces`, `accounts`, `memory_document_versions`, `instance_state`, `human_touches`;
  every other imported table needs a row in one of the first two.
- `bauherr import` runs the migrations first, so it works on a database that was only created.
- The `provider` of an LLM Connection is checked against the 15 presets after `config.provider` is applied; two
  accounts with the same `oidc_subject` (also `''`) stop the import.

## Needs outside the slice

- `ENCRYPTION_KEY_FILE`: the import reads only `--encryption-key` / `ENCRYPTION_KEY`, because `config::read_secret` is
  private. The key is needed only when the old database holds an unencrypted secret.
- New dependency `futures-core` (root `Cargo.toml`, already in the lock file through sqlx): `Stream` is the type sqlx
  returns for `COPY ... TO STDOUT` and for row streams, and no crate of the workspace named it yet.
