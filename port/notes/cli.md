# Notes: slice cli

## Defects

- `lint_pack` (port of `lint.ts`): an empty glossary file counts as missing (`!context` in the TypeScript); ported as is. Suggested fix: test for absence only.
- `STACK_TERMS` check reads `.ts` and `.sh` files too although the Avoid and path checks do not; ported as is (no such files in `pack/`).

## Dropped

- `seed` subcommand of the npm CLI (docker-run of `bun run seed`): owned by the seed slice (`bauherr seed`).
- `--version` flag text of the npm package: clap's own `--version`.
- Windows `cmd /c start` browser opening: the installer is Unix only (env file mode 600 uses unix permissions).

## Reduce later

- `init` opens the browser with `xdg-open`/`open` unless `--yes`; keep or drop with the owner.

## Deviations

- `PAYLOAD_SECRET` is no longer generated; new installs get `SECRET_KEY` and `ENCRYPTION_KEY`. An install whose env file still has `PAYLOAD_SECRET` keeps it (the server reads it as a fallback) and gets no `SECRET_KEY`.
- Project name hash is sha256 (first 6 hex) instead of sha1; an existing install keeps its stored `COMPOSE_PROJECT_NAME`.
- `Rust` removed from `STACK_TERMS` (spec section 9, open question 2, second option): the list names stacks of the customer repository.
- Errors print as `Error: <message>` (anyhow in `main`) instead of `bauherr: <message>`.
- Installed compose: services `init` (gateway files only), `db`, `gateway`, `migrate` (one-shot `bauherr migrate`), `app` (`bauherr serve`, healthcheck `bauherr healthcheck`), `worker` (`bauherr worker`, no healthcheck: it listens on no port; it waits for a healthy `app`). Secrets come from the env file, so the `bauherr-secrets` volume is gone.
- `upgrade` rewrites the install files for this binary's version with the stored port, gateway port and URL, runs preflight (ports skipped when the own stack runs) and `docker compose up -d --wait`.
- The template needs a Rust image whose entrypoint allows `bauherr <subcommand>` and which has `web/dist` and `pack/` at its working directory (config defaults).
