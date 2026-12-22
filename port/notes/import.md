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

- `checks.sql` repeats the word lists, the number ranges, the `>= 0` rules, the two Memory `CHECK`s and the unique
  keys of `0001_init.sql` that the old schema does not enforce, so that a row outside is named with table, id and
  value before anything is written. Without it the same row still stops the import, named by the Postgres error.
- The whole module, once production is imported.

## Deviations from `schema.md` 5

- Rows travel as `COPY (SELECT ...) TO STDOUT` into `COPY ... FROM STDIN`, not as `INSERT ... SELECT`: two databases,
  no extension. Every transformation is SQL on the old side, inside one `REPEATABLE READ READ ONLY` transaction.
- A byte-size difference is a note in the printed report, not a log line.
- Skipped beyond the three cases of 5.4, because the row hangs on a Workspace or Product that is gone: an agent session
  with no Workspace of its own and none through its agent key; a Memory version of scope `workspace` without Workspace
  or of scope `product` without Product.
- `agent_sessions` and `conversations` keep their own Workspace (`coalesce(own, parent's)`, 5.4). When the agent key
  or the record is in another Workspace, the printed report says so in a note; the import goes on. Sessions older
  than `20261119_170000_agent_key_workspace` can hold this shape.
- A reference that 5.4 does not name and that points at a skipped row (`request_drafts.record_id`,
  `proofs.attachment_id`, `conversation_files.message_id`) is not set NULL: the import stops and names the row.
- Stops with table and id before anything is written, beyond the list in 5: a number outside the new column's range
  or below 0 where the new schema says `>= 0` (`NaN` included), a `day` that is no calendar date, a Memory version
  whose `workspace_id` or `product_id` does not fit its scope, two rows with one unique key once `workspace_id` is
  taken from the parent (`records`, `mirror_items`, `repo_instruction_files`, `agent_sessions`), an account with two
  scopes in one Workspace.
- A row only a constraint refuses (nothing known is left; the test drops an old unique index to get one) is reported
  with the Postgres message and the first column of the row. The rest of the row is left out, because for `accounts`
  it holds the password hash.
- With a key and unencrypted secrets, the key must open at least one secret the old database holds encrypted, when
  there is one. Otherwise the import stops: sealed with another key, the server could not read them.
- Empty target: checked on `workspaces`, `accounts`, `memory_document_versions`, `instance_state`, `human_touches`;
  every other imported table needs a row in one of the first two.
- `import::run` brings the schema up itself: on a database without tables, or on the new schema without rows. A
  target with rows, or with tables but no `_sqlx_migrations` (the old database, for example), is refused before
  anything is changed. A refused import of a fresh database leaves the empty schema behind; the next run takes it.
- The `provider` of an LLM Connection is checked against the 15 presets after `config.provider` is applied; two
  accounts with the same `oidc_subject` (also `''`) stop the import.

## Needs outside the slice

- `crates/server/src/config.rs` (not this slice's file): `read_secret` is `pub` now, one word and a doc line, so that
  `bauherr import` reads `ENCRYPTION_KEY_FILE` the way `Config::keys` does. The key is needed only when the old
  database holds an unencrypted secret.
- The tests name their scratch copies of `old` per run and drop them with the value. `#[sqlx::test]` itself names its
  database by the test path, so two checkouts that run the same test at once on one server still collide there.
- New dependency `futures-core` (root `Cargo.toml`, already in the lock file through sqlx): `Stream` is the type sqlx
  returns for `COPY ... TO STDOUT` and for row streams, and no crate of the workspace named it yet.
