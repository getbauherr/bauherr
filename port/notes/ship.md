# Notes: slice ship

Files: `Dockerfile`, `.dockerignore`, `compose.yaml`, `.github/workflows/*`, `.githooks/*`, root `package.json` and `bun.lock`.

## Built

- `Dockerfile`: stages `web` (bun, `bun run build`), `claude` (node, `npm pack` of `@anthropic-ai/claude-code-linux-<arch>@2.1.312`, the version `@anthropic-ai/claude-agent-sdk` 0.3.312 pinned; override with `--build-arg CLAUDE_CODE_VERSION`), `build` (rust 1.99, dependency layer from empty crates, then the sources), runtime `debian:trixie-slim` with git, ca-certificates, run users `runner0..31` (uid/gid 10001..10032), `claude` and `bauherr` in `/usr/local/bin`, `/app/{web/dist,pack,CONTEXT.md}`. `HEALTHCHECK bauherr healthcheck`, `CMD bauherr serve`, `PORT=3000`. Build args: `BAUHERR_VERSION`, `BAUHERR_REVISION`, `BAUHERR_BUILD_DATE`, `BAUHERR_FEATURES` (staging passes `fake-forge`; the old `sed` on the Dockerfile is gone).
- Runs as root, no `USER` line: the worker claims a run user with setuid/setgid/chown, the app writes the root-owned 0700 gateway volume. Compose drops the worker's capabilities as before.
- `compose.yaml` (repository stack): the installed template `crates/server/src/cli/compose.yaml` with `build:` instead of the pinned image, `container_name: bauherr-db` and `127.0.0.1:54330` for Postgres. `ENCRYPTION_KEY` comes from `.env`. The template is unchanged; keep both in step by hand.
- CI `ci.yml`: `rust` (fmt, clippy -D warnings, test with `--all-features` against Postgres on 54340, generated ts-rs files committed, `pack lint`, clean tree, forbidden-names grep), `runner-root` (5 ignored tests in a root container), `web` (typecheck, lint, test, build, design.md lint), `build-image`, `smoke` (compose stack, SPA index, no `seed` subcommand in the release image, `pack lint` in the image, installer `init`/`status`/`down` with the checkout's binary and `BAUHERR_VERSION=dev`).
- `release.yml`: the `npm` job is gone (the CLI is in the image); `release` needs `image`. `cut-rc.yml`: the `eval-intake` gate is gone. `staging.yml`: builds with `BAUHERR_FEATURES=fake-forge`, runs `bauherr migrate` then `serve`.
- Hooks: pre-commit runs `cargo fmt --all --check` when Rust is staged and `bun run typecheck` when web TypeScript is staged; pre-push runs fmt, clippy, typecheck and lint.
- Root `package.json`: workspaces `["web"]`, scripts `typecheck`, `lint`, `test`, `build`; `@playwright/test` removed; `bun.lock` regenerated.

## Run here

Image built as `bauherr-rust-port:dev`; `bauherr migrate`, `serve` (log line, `bauherr healthcheck` exit 0, container health `healthy`, `GET /` returns the SPA index), `worker` (starts, healthcheck pattern matches), `pack lint`, `claude --version` 2.1.312, user 10032 present, `seed` absent. `docker compose config` valid. Workflow YAML parsed (Bun YAML). Root runner tests: 4 of 5 pass (see Defects).
Only written, not run: every GitHub workflow, the hooks (syntax checked), the compose stack (`up`), the arm64 build.

## Defects

- `crates/runner` root-only test `work::tests::a_daemon_of_the_run_user_is_dead_before_the_push_token_is_used` fails in a root container (`Ended::Failed`, expected `Accepted`); the other four pass with `--init`, `GIT_CONFIG_GLOBAL` and `--test-threads=1`. The `runner-root` job stays red until it is fixed (suggested: read the failure reason of the run; the fixture directory is likely not traversable by the run user).
- `work::tests::a_process_the_agent_left_in_the_background_is_dead_before_the_push_token_is_used` fails when the test process is not run under an init that reaps zombies (`kill -0` finds the dead child); it passes in `docker run --init`. It failed in the sandbox-free workspace run here for that reason; CI runners reap.
- The root-only tests clone a root-owned local repository as a run user; git refuses that (dubious ownership) unless `GIT_CONFIG_GLOBAL` points to a file with `safe.directory = *`, which the runner takes from the host environment. Suggested fix: the fixture chowns the origin to the run uid.

## Dropped

- CI: Playwright jobs `e2e` and `e2e-fake` (`apps/server/e2e`, `seed:e2e`, `e2e-oidc.sh`, burn-in, flaky report), `gateway-validate` (`test:gateway` is TypeScript), `a11y:coverage`, `design:check` (DESIGN.md equals tokens.json), the `cli` job (npm pack), `cli-smoke` through npx (replaced by `smoke`), the `eval-intake` gate of cut-rc, the npm publish job of release.
- `.github/scripts/e2e-flakes.sh` is now unused (not deleted).

## Reduce later

- `smoke` builds the checkout's binary with cargo for the installer check because a binary extracted from the Debian trixie image may not run on the Ubuntu runner (glibc).
- `runner-root` compiles the runner tests in a container with its own target cache.

## Needs (other owners)

- `eslint.config.mjs` has no block for `web/`: `eslint .` lints nothing there, and `eslint web/x.ts` fails with a parse error. Add `files: ['web/**/*.{ts,tsx}']` with the typescript-eslint parser; plain `recommended` reports two `no-unused-vars` errors (`web/src/core/events.ts:88`, `web/src/core/forge/limits.ts:5`). Then the pre-commit hook can lint staged web files instead of typechecking.
- A Rust replacement for `eval:intake` (cut-rc gate), the gateway-config validation against the real binary, and Rust-era browser e2e (`bauherr seed e2e` exists only with `--features fake-forge`).
- Docs that tell users `npx bauherr init` must now say how to run `bauherr init` from the image (needs the Docker socket and the target folder mounted at the same path).
- The first Rust release tag decides whether the `v0.x` line continues.
