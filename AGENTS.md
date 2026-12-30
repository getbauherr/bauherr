# AGENTS.md

Bauherr is an AI software factory: it turns forge issues into reviewed, verified pull requests through staged runs of AI roles.
One Rust binary (`bauherr`: server, worker, CLI) and a React single-page app, on Postgres 17.

## Commands

```bash
docker run -d --name bauherr-test-pg -p 127.0.0.1:54340:5432 -e POSTGRES_USER=bauherr -e POSTGRES_PASSWORD=bauherr -e POSTGRES_DB=bauherr postgres:17
export DATABASE_URL=postgres://bauherr:bauherr@127.0.0.1:54340/bauherr
cargo fmt --all
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
cargo run -q -p bauherr-server -- pack lint
```

Runner tests that claim real uids are ignored by default and need root:

```bash
docker run --rm --init -v "$PWD:/repo" -w /repo -e CARGO_TARGET_DIR=/repo/target-root -e CARGO_HOME=/repo/target-root/cargo -e GIT_CONFIG_GLOBAL=/tmp/gitconfig rust:1.99-trixie bash -c "printf '[safe]\n\tdirectory = *\n' > /tmp/gitconfig && chmod 644 /tmp/gitconfig && cargo test --locked -p bauherr-runner --all-features -- --ignored --test-threads=1"
```

Web app:

```bash
bun install --frozen-lockfile
bun run typecheck
bun run lint
bun run test
bun run build
```

Run the pre-push checks before every push; the hooks in `.githooks/` are installed by `bun install`.

## Where things live

| Path | Content |
|---|---|
| `crates/core` | Pure rules: record, events, lifecycle, stages, view derivations. No IO; time is an argument. |
| `crates/forge` | The forge port, GitHub, GitLab and the fake forge. |
| `crates/runner` | Runs one role: clone, `claude` CLI, credential proxy, guards, uid pool. |
| `crates/server` | Binary `bauherr`: JSON API, MCP, engine, mirror, forge writer, jobs, gateway, CLI, import, migrations. |
| `web/` | The single-page app (React, Vite, shadcn/ui, assistant-ui). |
| `pack/` | Roles, rules and skills handed to runs. |
| `deploy/` | Gateway config template, model catalogs, database init. |
| `docs/` | Product and design documentation. |

How the processes fit together: [docs/architecture.md](docs/architecture.md). Domain language: [CONTEXT.md](CONTEXT.md). UI language: [DESIGN.md](DESIGN.md). Adding migrations and providers: [CONTRIBUTING.md](CONTRIBUTING.md).

## Conventions

- **Errors:** `ApiError` in `crates/server/src/error.rs` is the server's one error enum. A refusal the UI shows as a sentence is not an error: answer 200 with `ActionResult` or `FormState` (`api/forms.rs`).
- **Access:** use the extractors in `api/extract.rs` (`Session`, `ProductOwner`, `Bauherr`, `Admin`, `AgentKey`). No access is an empty 404, like a missing row.
- **Time:** `Clock` from `AppState`; no `Utc::now()` elsewhere.
- **Record writes:** `db::with_record_lock` for `advance` and every read-then-write of a record.
- **SQL:** no `query!` macros; builds need no database. Query functions take `impl PgExecutor<'_>` or `&mut PgConnection`.
- **Forge:** only `forge_io` calls the forge. Others read through `forge_io::reader` and write through `forge_io::writer::ForgeWriter`.
- **Engine calls:** hold no pool connection across a `state.engine` call.
- **Types:** API types derive `ts_rs::TS`; `cargo test` writes them to `web/src/api/generated`. Commit them; never edit them by hand.
- **Lints:** `unsafe_code` is forbidden; `unwrap`/`expect` are denied outside tests.
- **Dependencies:** declare in the root `[workspace.dependencies]`, then `name.workspace = true`. TLS is aws-lc-rs only; a feature that pulls `ring` panics at the first connection.
- **Tests:** `#[sqlx::test]` gives each test its own migrated database. Server tests live in `crates/server/tests/<area>.rs` and use `mod common;` (`TestApp`, `World` and row factories); `tests/harness.rs` is the example.

## The rules are the tools

The lints in `Cargo.toml`, `eslint.config.mjs`, `web/tsconfig.json`, `bauherr pack lint` and the tests are the rules.
If one of them fails, the message says what to do instead; do not work around it.
The comment rule is `pack/rules/no-comments.md`.

## UI

- shadcn/ui only: `@/components/ui/*`, never a raw `button`, `input`, `select`, `textarea`, `dialog`, `table` or `@radix-ui/*` in a page.
- Every chat is assistant-ui (`@assistant-ui/react`); new components come from the shadcn or assistant-ui registry (`web/registry.lock.json`).
- Language and tokens: [DESIGN.md](DESIGN.md). Reference designs: [docs/design/mockups/](docs/design/mockups/); link designs by that path, never `~/`.

## Judgment, which no check enforces

- Prefer the boring solution; build nothing speculative.
- Ask in one round, numbered, each question with a recommended answer worded so that "yes" accepts it.
  Finding facts is your job, not the person's.
- End every run with a handoff written for a stranger who has not seen the run.
- Proceed, then present; stop only for actions that cannot be undone.
- Lead a card with the decision; evidence is a pointer, not prose.
- Add one automation at a time, and only on a loop that already produces clean output.
