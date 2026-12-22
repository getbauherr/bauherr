# Notes: slice cli

## Defects

- `lint_pack` (port of `lint.ts`): an empty glossary file counts as missing (`!context` in the TypeScript); ported as is. Suggested fix: test for absence only.

## Dropped

- `seed` subcommand of the npm CLI (docker-run of `bun run seed`): owned by the seed slice (`bauherr seed`).
- `--version` flag text of the npm package: clap's own `--version`.
- Windows `cmd /c start` browser opening: the installer is Unix only (env file mode 600 uses unix permissions).

## Reduce later

- `init` opens the browser with `xdg-open`/`open` unless `--yes`; keep or drop with the owner.

## Deviations

- `PAYLOAD_SECRET` is no longer generated; new installs get `SECRET_KEY` and `ENCRYPTION_KEY`. An install whose env file still has `PAYLOAD_SECRET` keeps it (the server reads it as a fallback) and gets no `SECRET_KEY`.
- Project name hash is sha256 (first 6 hex) instead of sha1; an existing install keeps its stored `COMPOSE_PROJECT_NAME`.
- Installed compose: services `init` (gateway files only), `db`, `gateway`, `migrate` (one-shot `bauherr migrate`), `app` (`bauherr serve`, healthcheck `bauherr healthcheck`), `worker` (`bauherr worker`, healthcheck greps `worker` in `/proc/1/cmdline`; waits for `migrate`, not for `app`). Secrets come from the env file, so the `bauherr-secrets` volume is gone.
- `upgrade` rewrites the install files for this binary's version with the stored port, gateway port and URL, runs preflight (ports skipped when the own stack runs) and `docker compose up -d --wait`.
- The template needs a Rust image whose entrypoint allows `bauherr <subcommand>` and which has `web/dist` and `pack/` at its working directory (config defaults).
- Image tag is `BAUHERR_VERSION` (set by the image), else the crate version.
- `init` and `upgrade` run `docker compose up -d --wait --remove-orphans`, so the old `poller` container goes.

## Needs (other owners)

- `api/health.rs` `probe` accepts only 200 and `/api/health` answers 503 while a schedule is stale; the `app` healthcheck therefore stays red until the worker refreshed the schedules. Suggested fix: the probe treats any HTTP answer as alive, or probes a path without the schedule check.
