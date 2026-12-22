# Spec: cli-pack-deploy-ci

Area: `packages/cli`, `pack/`, `deploy/`, `Dockerfile`, `compose.yaml`, `.github`, `.githooks`, `apps/server/scripts` (not the two job scripts), `scripts/`, eslint/tsconfig/package.json/bunfig/playwright config.
Purpose: the npx installer + pack linter, the container topology, the CI/release/deploy pipeline, and the lint/structure rules that encode product rules. The Rust port needs: a `bauherr` binary (installer, pack lint, serve, worker, poll, seed), a Dockerfile, a compose file, rewritten CI, and Rust-side equivalents of the product-rule lints (section 3.6).

## 1. Inventory

| Path | Lines | Role |
|---|---|---|
| packages/cli/src/cli.ts | 181 | CLI entry: init/up/down/status/seed/pack lint |
| packages/cli/src/lint.ts | 118 | `pack lint` engine |
| packages/cli/src/preflight.ts | 50 | docker/compose/port checks, `CliError` |
| packages/cli/src/render.ts | 65 | compose.yaml rewrite, `.env` write, project name |
| packages/cli/test/cli.test.ts, lint.test.ts | 115, 74 | pins (section 8) |
| packages/cli/package.json, tsconfig*.json, README.md, .gitignore | 32, 8, 5, 11, 2 | npm pkg `bauherr` v0.0.1 (CI overwrites with tag version), bin `dist/cli.js`, files `dist`,`templates`, dep `yaml` (unused in src, see 7), engines node >=22.14 |
| pack/pack.yaml | 16 | pack manifest: name core v0.1.0, roles builder{tier standard}, verifier{strong}, reviewer{strong}; 1 rule, 6 skills |
| pack/agents/bauherr-builder.md | 16 | Claude Code subagent (sonnet) that works one Run through MCP tools |
| pack/rules/no-comments.md | 9 | rule: no code comments in apps/ packages/ |
| pack/skills/{intake,brief,build,review,verify,retro,request}.md | 52,81,66,42,80,27,35 | stage prompts (product behaviour, see 3.4); `request.md` is NOT in pack.yaml |
| deploy/db-init.sql | 1 | `CREATE DATABASE gateway OWNER bauherr;` |
| deploy/gateway/config.yaml.tmpl | 87 | agentgateway config template, `__GATEWAY_DATABASE_URL__` placeholder |
| deploy/gateway/catalogs/anthropic.json, greenpt.json | 35, 386 | model price catalogs (rates per MTok: input/output/cacheRead/cacheWrite); anthropic: claude-haiku-5-5, sonnet-5-5, opus-5-5 (generatedAt 2026-10-01); greenpt: ~35 models |
| Dockerfile | 26 | single image for app+worker+poller |
| compose.yaml | 115 | stack: init, db, gateway, app, worker, poller |
| .github/workflows/ci.yml | 343 | PR/merge-queue/main gate |
| .github/workflows/{cut-rc,promote,release,deploy,staging,production,site}.yml | 68,34,163,61,112,57,22 | release + deploy pipeline |
| .github/scripts/*.sh (8) | 24,8,7,31,8,13,10,15 | helpers: e2e-flakes, is-tip, merged-sha, rc-tags, report-check, trigger-deploy, trigger-time, wait-health |
| .github/CODEOWNERS, ISSUE_TEMPLATE/{bug,change}.yml | 1,24,21 | `* @sbuckpesch`; 2 issue forms |
| .githooks/pre-commit, pre-push | 4, 8 | eslint on staged ts; typecheck+lint on push; both skip when `$CI` set |
| apps/server/scripts/*.ts, *.sh | see 3.7 | build/test/seed/eval/check scripts |
| eslint.config.mjs | 250 | all structural rules (3.6) |
| scripts/measure-limits.mjs | 27 | dev tool: counts eslint size violations at tighter limits (defaults lines 270, fn 50, complexity 9, len 120) |
| tsconfig.base.json, apps/server/tsconfig{,.core}.json, packages/*/tsconfig*.json | 16,13,21,... | strict TS; `tsconfig.core.json` re-checks `src/core`, `src/modules` + 9 lib files with `noUncheckedIndexedAccess` + `exactOptionalPropertyTypes` |
| package.json (root), apps/server/package.json, packages/{adapters,runner}/package.json | 28,89,28,26 | bun workspaces `apps/*`,`packages/*`; trustedDependencies sharp, esbuild |
| apps/server/bunfig.toml | 4 | `[test] root="tests" preload=./tests/bun-preload.ts timeout=120000` |
| apps/server/playwright.config.ts | 56 | e2e project split (3.5) |
| eslint-suppressions.json / .ceiling.json (root, not in scope list) | 3 / 15 | `{}` / `{ "count": 0 }`; `lint-suppression-ceiling.test.ts` pins count never grows |

## 2. Public surface

### 2.1 CLI (`npx bauherr`, bin `bauherr`)

Global flags (node `parseArgs`): `--dir` (default `bauherr`, resolved to abs), `--port`, `--gateway-port`, `--url`, `--yes|-y`, `--volumes`, `--anthropic-key-file`, `--admin-password-file`, `--pack` (default `pack`), `--context` (default `CONTEXT.md`), `--help|-h`, `--version|-v` (prints package.json version). No command or `--help` prints usage. Errors: `CliError` -> stderr `bauherr: <msg>`, exit 1; any other exception rethrown.

| Command | Behaviour | Side effects |
|---|---|---|
| `init` | `chooseSettings` (see below) -> `preflight` -> `writeProject` -> `docker compose --project-directory <dir> up -d --wait` -> prints `Bauherr <ver> is running: <url>`; opens browser (`open`/`cmd start`/`xdg-open`) unless `--yes` | writes `<dir>/compose.yaml`, `<dir>/deploy/**`, `<dir>/.env` (mode 600) |
| `up` | if no `<dir>/compose.yaml`: run `init` with yes=true; else `compose up -d --wait` | |
| `down` | `compose down` (`down -v` with `--volumes` deletes data) | |
| `status` | `compose ps` | |
| `seed` | `compose run --rm --no-deps -T [-v file:/run/anthropic-key:ro -e ANTHROPIC_API_KEY_FILE=/run/anthropic-key] [-v file:/run/admin-password:ro -e BAUHERR_ADMIN_PASSWORD_FILE=/run/admin-password] -e BAUHERR_ADMIN_EMAIL -e GITHUB_TOKEN app sh -c 'cd /repo/apps/server && bun run seed'` | creates Admin user, Workspace `getbauherr`, connections `github`/`anthropic`, product `bauherr`, repo, ticket source (see 3.7 seed-workspace0) |
| `pack lint` | `lintPack({packDir: resolve(--pack), contextFile: --context})`; findings -> `pack lint: N finding(s)\n<file:line: msg>` exit 1; none -> `pack lint: ok`. Any other `pack <x>` -> Unknown command | read-only |
| other | `Unknown command: <cmd>` + usage; not installed (no compose.yaml in dir) -> `No Bauherr install in <dir>. Run: npx bauherr init --dir <dir>` | |

`chooseSettings`: port = flag ?? existing `.env` PORT ?? `3000`; gateway port = flag ?? `.env` GATEWAY_PORT ?? `4000`; public URL = flag ?? `.env` PUBLIC_URL ?? `http://localhost:<port>`. Without `--yes` each is asked via readline `Q [default]`. Validation: `^\d+$` and 1..65535 else `Invalid port: <p>`; gateway port must differ from port (`--port and --gateway-port must differ`).
`preflight(port,{skipPort,gatewayPort})`: (1) `docker --version` missing(ENOENT) -> "Docker is not installed or not on PATH. Install Docker: https://docs.docker.com/get-docker/"; (2) `docker info` !=0 -> "The Docker daemon is not reachable. Start Docker (Desktop) and retry."; (3) `docker compose version` !=0 -> "Docker Compose v2 is missing. Install the compose plugin: https://docs.docker.com/compose/install/"; (4) unless `skipPort`: `portFree(port)` (bind test) else "Port N is already in use. Pick another with --port."; gateway port likewise "...--gateway-port.". `skipPort` is true when `docker compose ps -q app` returns an id for this install dir (own stack holds the port).

### 2.2 render.ts (installer file generation)

| Function | Behaviour |
|---|---|
| `cliVersion()` | reads `../package.json` version |
| `renderCompose(template, version)` | repo-root compose.yaml -> installed one: replace `${BAUHERR_VERSION:-dev}` with version; delete the `  build:` block (regex `^  build:\n(?:    .*\n)+`); drop lines containing `container_name:` and `ports: ["127.0.0.1:54330:` (db host port); replace `PAYLOAD_SECRET_FILE: /run/secrets/payload_secret` with `PAYLOAD_SECRET: ${PAYLOAD_SECRET:?run bauherr init}` and `ENCRYPTION_KEY_FILE: ...` with `ENCRYPTION_KEY: ${ENCRYPTION_KEY:?run bauherr init}` |
| `projectName(dir)` | `<slug>-<sha1(abs path)[0..6]>`; slug = basename lowercased, non `[a-z0-9_-]` -> `-`, leading non-alnum stripped, fallback `bauherr` |
| `parseEnv/readEnv` | regex `^([A-Za-z_][A-Za-z0-9_]*)=(.*)$` per line (no quoting) |
| `writeEnv(dir, {PORT,GATEWAY_PORT,PUBLIC_URL})` | merge over existing `.env` (unknown keys survive); set `COMPOSE_PROJECT_NAME` only if absent; `PAYLOAD_SECRET`, `ENCRYPTION_KEY` = 32 random bytes hex only if absent/empty; file mode 600 (write + chmod) |
| `writeProject(dir, version, settings)` | mkdir; write rendered compose.yaml; copy `templates/deploy/` -> `<dir>/deploy`; writeEnv. `templates/` is produced at CLI build: `rm -rf templates && cp ../../compose.yaml templates/ && cp -r ../../deploy templates/` |

Port requirement: installed compose is derived from the repo compose by regex string surgery, so any compose edit must keep these anchors (test pins them, 8).

### 2.3 lint.ts (`pack lint`)

`lintPack({packDir, contextFile}) -> Finding[] {file,line,msg}`. Files walked: recursive under packDir, `*.md|yml|yaml|ts|sh`, sorted, `/`-separated. Checks, in order:

| # | Check | Rule / constants |
|---|---|---|
| 1 | Size caps (only on matching path) | `(stacks/<x>/)?roles/*.md` role profile 40 lines/3000 B; `rules/*.md` rule 60/4000; `skills/*.md` skill file 100/6000; `templates/*.md` template 70/4000. Line count excludes one trailing `\n`. Line overflow reported at line cap+1 `The <kind> has N lines; the cap for a <kind> is M. Split it or cut it.`; bytes at line 1 `The <kind> is N bytes; ...` |
| 2 | Cited pack paths exist (md/yaml files) | regex `(?<![\w/.<>-])((?:rules\|skills\|hooks\|templates\|roles\|presets\|stacks)\/[\w.-]+(?:\/[\w.-]+)*)`, trailing `.`/`-` trimmed; missing -> `It cites <p>, which does not exist in the pack.` |
| 3 | Relative links exist | `](./..` or `](../..)` (no `#`, no whitespace); only checked when target resolves inside packDir; `It links <l>, which does not exist in the pack.` |
| 4 | Glossary Avoid terms | read `contextFile` (CONTEXT.md); lines starting `_Avoid_:`; split on commas not inside parentheses; keep terms with whitespace (2+ words) and without `(`; case-insensitive, whitespace-flexible, word boundaries `(?<![\w-])..(?![\w-])`; `It uses "<term>", which <contextFile> lists under Avoid.` Missing glossary -> finding `The glossary was not found, so its Avoid terms were not checked.` (file contextFile line 1) |
| 5 | Stack names only under `stacks/` | `STACK_TERMS` = TypeScript, JavaScript, React, Next.js, Vue, Angular, Svelte, Node.js, Laravel, PHP, Python, Django, Rails, Ruby, Java, Kotlin, Swift, Rust, Golang; regex `(?<![\w.])(..)(?![\w])` global, case-sensitive, on every non-`stacks/` file incl. ts/sh; `It names <X>; stack names belong under stacks/, not in the core pack.` |

Output paths made `packDir/<file>`; CLI shows them relative to cwd. NOTE for port: the core pack must not name "Rust"/"TypeScript" (rule 5); `pack/rules/no-comments.md` and `skills/*` reference TS/bun tooling and must be rewritten for the Rust repo without tripping this lint (see 9).

### 2.4 Scripts exposed to other areas

| Script | Used by | Contract |
|---|---|---|
| `GET /api/health` (server, consumed by CI) | staging smoke, wait-health, trigger-time, compose healthcheck uses `/login` | `{ok, version, commit(7 chars or "unknown"), startedAt(ISO)}`; HTTP 503 `{ok:false, stale:[...], ...}` when stale jobs; `version` = `BAUHERR_VERSION` or `dev`, `commit` = first 7 of `BAUHERR_REVISION` |
| `rc-tags.sh next patch\|minor\|major` | cut-rc | prints `<next rc tag> <last final tag or empty>`; next = last final `vX.Y.Z` bumped; `-rc.N+1` of that target if an RC line exists, else `-rc.1`; no final tag yet = base 0.0.0 |
| `rc-tags.sh promote [vX.Y.Z-rc.N]` | promote | prints `<rc> <final>`; default newest RC (sort -V over all RCs); errors: not an RC tag, tag missing, not the newest RC of that version, final exists |
| `is-tip.sh <sha>` | staging deploy | `true` iff sha == tip of default branch (gh api) |
| `merged-sha.sh <issue>` (stdin = closed PRs JSON) | production | merge_commit_sha of newest merged PR whose head ref starts `bauherr/<issue>-`; error if none |
| `report-check.sh` | staging, production | POST check-run `$CHECK` (default `production`) on `$SHA`, conclusion success iff `$STATUS == success`, details_url `$RUN_URL`; warning+exit 0 if no sha |
| `trigger-deploy.sh <staging\|production> <image\|version>` | staging, deploy | POST `$DEPLOY_TRIGGER_URL` form: `token`, `ref=main`, `variables[BAUHERR_TARGET]=<target>`, `variables[BAUHERR_IMAGE]` (staging) or `variables[BAUHERR_VERSION]` (production); prints `deploy pipeline: <web_url>`. The receiving pipeline is the operator's (GitLab-compatible), not in this repo |
| `trigger-time.sh <url> <field> <expected>` | staging, deploy | prints UTC `%Y-%m-%dT%H:%M:%S.%3NZ` now, or nothing if `<url>/api/health` already has `.ok==true and .<field>==expected` |
| `wait-health.sh <url> <field> <expected> [minutes=15] [after]` | staging, deploy | polls every 10 s, `curl --max-time 10`; success when `.ok==true and .[field]==expected and (after=="" or .startedAt > after)` (string compare); error after deadline |
| `e2e-flakes.sh <shard> <report.json>` | ci e2e-fake | jq over Playwright JSON: tests with status `flaky`; step-summary table; non-required check run `e2e-flaky (shard N)` conclusion neutral if n>0 else success, output.text = JSON `[{shard,file,title}]` (title = describe path joined ` › `); always exit 0 |

## 3. State machines and invariants

### 3.1 Container topology (compose.yaml)

| Service | Image / cmd | Role | Depends on | Health | Notes |
|---|---|---|---|---|---|
| init | `alpine:3`, one-shot | creates `/run/secrets/payload_secret`, `encryption_key` (32 random bytes hex, only if empty), chmod 0600 files / 0700 dirs; mkdir `/gateway/{providers,catalogs}`; copy catalogs; render `/gateway/config.yaml` from template by `sed s|__GATEWAY_DATABASE_URL__|$GATEWAY_DATABASE_URL|` **only if config.yaml absent/empty** (afterwards Bauherr owns `llm.models`); chmod 0600 | - | completes | volumes bauherr-secrets, bauherr-gateway, `./deploy/gateway` ro |
| db | `postgres:17`, `-c max_connections=300` | Postgres; creates DB `gateway` via `deploy/db-init.sql` (initdb.d/10-gateway.sql) | - | `pg_isready -U bauherr` 5s x10 | user/pass/db `bauherr`; container_name `bauherr-db`, host `127.0.0.1:54330:5432` (stripped in installed compose); volume bauherr-pg |
| gateway | `cr.agentgateway.dev/agentgateway:v1.8.1@sha256:d6298255...b695`, `-f /gateway/config.yaml`, `user: "0"` | LLM proxy/cost log. `127.0.0.1:${GATEWAY_PORT:-4000}:4000` loopback only; admin API :15000 internal only, unauthenticated; `restart: unless-stopped`; /gateway mounted ro | db healthy, init done | none | **never downgrade image** (migrates request-log DB; v1.7.0 migration 3) |
| app | built image, `ports ${PORT:-3000}:3000` | Next server | db healthy, init done, gateway started | node fetch `http://127.0.0.1:3000/login` ok; 10 s, 12 retries, start_period 30 s | |
| worker | same image, `bun run jobs` (= `tsx scripts/jobs-runs.ts`) | agent Runs pool; `BAUHERR_MAX_RUNS` default 2 | app healthy | `pgrep -f jobs-runs` 15 s x3 | `read_only: true`; tmpfs `/tmp:exec,nosuid,mode=1777,size=4g`, `/root:mode=0700,size=256m`; `cap_drop ALL`, `cap_add CHOWN DAC_OVERRIDE FOWNER SETUID SETGID`; `no-new-privileges` |
| poller | same image, `bun run jobs:poll` (= `tsx scripts/reclaim-orphans.ts; payload jobs:run --queue poll --handle-schedules --cron "*/5 * * * * *"`) | minute/5-second scheduled jobs (forge polling etc.) | app healthy | `pgrep -f jobs:run` | |

Shared env (`x-app` anchor, all three app images): `DATABASE_URL=postgres://bauherr:bauherr@db:5432/bauherr`, `GATEWAY_URL=http://gateway:4000`, `GATEWAY_ADMIN_URL=http://gateway:15000`, `GATEWAY_DATABASE_URL=postgres://bauherr:bauherr@db:5432/gateway`, `GATEWAY_CONFIG_DIR=/gateway`, `GATEWAY_PORT` (4000), `GATEWAY_PUBLIC_URL`, `BAUHERR_PRICES_REFRESH` (daily price refresh, default on, `0` air-gapped), `BAUHERR_PRICES_URL`, `PAYLOAD_SECRET_FILE=/run/secrets/payload_secret`, `ENCRYPTION_KEY_FILE=/run/secrets/encryption_key`, `PUBLIC_URL` (default `http://localhost:3000`; localhost = polling mode, public URL enables webhooks), `BAUHERR_ENABLE_ADMIN`, `BAUHERR_MAX_RUNS`, `LOG_LEVEL`, `DATABASE_POOL_MAX` 20, `DATABASE_POOL_TIMEOUT_MS` 10000, `LOGIN_IP_MAX_ATTEMPTS` (failed sign-ins per IP/min, 0 = off), `TRUSTED_PROXY_HOPS`, `OIDC_ISSUER|CLIENT_ID|CLIENT_SECRET` (empty issuer = password login only). Volumes: `bauherr-secrets:/run/secrets:ro`, `bauherr-gateway:/gateway`.
Start order: db -> init -> gateway -> app(healthy) -> worker, poller. Worker runs as root only to spawn each Run as its own user (next).

### 3.2 Dockerfile

- Base `node:24-slim` + bun binary copied from `oven/bun:1.4.5-debian@sha256:3dddea58...aa5fe8019c62` (bunx symlink); apt: `git ca-certificates procps`.
- 32 unprivileged users `runner0..runner31`, uid=gid `10001+i`. Invariant: Run slot i runs as `FIRST_RUN_UID + slot` (`RUN_SLOTS` in `packages/runner/src/identity.ts`; keep the 32 in sync, `FIRST_RUN_UID=10001`). Each concurrent Run drops to its own user for agent, its git and proof commands. Port: same pool or per-Run sandbox; `BAUHERR_MAX_RUNS` default 2 must be <= 32.
- Layering: manifests + `bun.lock` -> `bun install --frozen-lockfile` (cache mount `bun-cache`) -> `COPY . .` -> `bun run build:packages && PAYLOAD_SECRET=build ENCRYPTION_KEY=build bun run --filter server build` (cache mount `next-cache`).
- Last layers (so they do not bust build cache): `ARG BAUHERR_VERSION=dev BAUHERR_REVISION= BAUHERR_BUILD_DATE=` -> `ENV` of same; read at runtime (`appVersion()`), never at build time. `ENV NODE_ENV=production PORT=3000 HOSTNAME=0.0.0.0`; `WORKDIR /repo/apps/server`; `CMD next start`; EXPOSE 3000.
- Staging test build: workflow inserts `ARG BAUHERR_TEST_BUILD=1` after `COPY . .` (sed on `^COPY \. \.$`) so the marker is inlined at build; the shipped Dockerfile never has it.

### 3.3 Fake-forge guard (product invariant)

`BAUHERR_E2E_FAKE_FORGE=1` swaps every forge/LLM-chat backend for in-memory fakes. Allowed only outside production or in a test build (`BAUHERR_TEST_BUILD=1` inlined at build). In a production image the process must refuse to start with `BAUHERR_E2E_FAKE_FORGE must not be set in production` (CI job `e2e` runs the image with both vars and requires that log line and a non-2xx `/login`). Port: a compile-time feature (`cfg(feature="test-forge")`) that is absent from the release binary replaces the runtime marker; keep the CI check that the release image rejects/lacks it.

### 3.4 Pack (product behaviour carried by prompt files)

Pack is data, loaded by the server into the ContextPack (not by this area); port must carry the files verbatim (adjusted for stack names). Stage vocabulary: stages intake, brief, build, review(verify), verify, retro (+ request chat); roles builder/verifier/reviewer; tiers standard/strong. Constants quoted in prompts: intake `reason` <= 300 chars, <= 5 questions per round; brief 3-7 criteria, plan <= 7 steps, mockup HTML <= 1 MB, mockup image <= 2 MB, <= 12 images/run; heartbeat at least every minute; criterion status `met|partial|missing` (self-check), `met|open` (heartbeat), proof kinds `screenshot|mockup|before|after|command|text|url`; widths 1280 (and 390); finding axes `spec|standards|security`; finding states `open|fixing|fixed|invalid`; `stateTable` outcomes `done|failed|retried|given-up`; relations `blocked-by|part-of` `{type,ticket,reason}`; intake outcomes `accepted|needs-info|duplicate|not-planned|not-a-bug|disputed`; types `bug|change|question|chore`; verdict `pass|changes`; request-chat output JSON and retro output JSON schemas in skills. The prompts name MCP tools: `heartbeat, attach_proof, fetch_file, submit, release, ask, connect, next_work` (agent file allowlist `mcp__bauherr__*`), output files `.bauherr/proofs.json`, `.bauherr/plan.md` path conventions, `docs/design/mockups/`. These names are a contract between pack and MCP server in the Rust port.
Pack-level invariants enforced by `pack lint` (2.3) and by `apps/server/tests/verify-skill.test.ts`, `core/context-pack.test.ts` (server area).

### 3.5 CI pipeline (what gates what)

Required-for-merge is not in repo (branch protection); jobs below run on `pull_request`, `merge_group`, `push main`. Concurrency: group `ci-<workflow>-<ref|sha>`, cancel-in-progress only for PRs. All actions pinned by SHA; `permissions: contents: read` default.

| Job (ci.yml) | Needs | Steps / gate |
|---|---|---|
| check | postgres:17 svc (54330) | bun 1.4.5, `bun install --frozen-lockfile`, `bun run typecheck`, `bun run lint`, design check (`design:check` + `bunx design.md lint DESIGN.md`), `a11y:coverage`, server tests shard 1/3 (env `BAUHERR_FORBIDDEN_NAMES` secret), then `test -z "$(git status --porcelain)"` (tests must leave tree clean) |
| test (matrix shard 2,3; fail-fast false) | postgres | build:packages, server tests shard N/3; shard 3 also `bun run --filter './packages/*' test`; always: clean-tree check |
| build-image | - | buildx, build `ghcr.io/getbauherr/bauherr:dev`, gha cache, upload tar artifact (1 day) |
| e2e | build-image | load image, `docker compose up -d --no-build --wait app`; seed via `bun run seed:e2e` inside app container with random password file; **fake-forge refusal check** (3.3); Playwright in `mcr.microsoft.com/playwright:v1.64.1-noble`, `E2E_WORKERS=3`, `LOGIN_IP_MAX_ATTEMPTS=1000`; on failure upload report + app log |
| e2e-fake (matrix shard 1,2) | postgres | secrets via `openssl rand`, `build:packages`, `gen:migrations`, test build `BAUHERR_TEST_BUILD=1 bun run --filter server build`, start server, `seed:e2e`, `e2e-oidc.sh` (fake OIDC :4010 + second server :3001), Playwright `--shard N/2`, `E2E_RETRIES=1`, JSON report -> `e2e-flakes.sh`; shard 1 on PRs: changed `apps/server/e2e/*.spec.ts` (diff `--diff-filter=AMR`) run through `e2e-burnin.sh` = 3 passes each on fresh DB (`DROP SCHEMA public CASCADE`), no retries, `E2E_WORKERS=3` |
| cli | - | build:packages, `bun run --filter bauherr test`, `node packages/cli/dist/cli.js pack lint`, `npm pack --dry-run` |
| gateway-validate | - | pull gateway image from compose.yaml (3 tries x 10 s; registry outage = warning, skip), `bun run --filter server test:gateway` (validates generated gateway config against the real binary; fails red) |
| cli-smoke | build-image | pre-pull gateway (5 tries, backoff i*15 s), `npm pack` CLI, tag image `ghcr.io/getbauherr/bauherr:<cli version>`, `npx file:<tgz> init --yes --dir $RUNNER_TEMP/smoke --port 3010`, curl `/login` retry 10, `status`, always `down --volumes` |

| Workflow | Trigger | Does |
|---|---|---|
| staging.yml `staging` | push main | test-build image (Dockerfile.staging with `BAUHERR_TEST_BUILD=1`, build-args VERSION=staging, REVISION=sha), run against Postgres :5432 with random PAYLOAD_SECRET/ENCRYPTION_KEY, require `/api/health` `.ok==true and .commit == sha[0:7]`, push `ghcr.io/getbauherr/bauherr:sha-<sha>`, report check `staging` on sha (always). Group `staging-<sha>`, no cancel |
| staging.yml `deploy` | after staging | group `staging-deploy` cancel-in-progress; `is-tip.sh` skip if sha no longer tip; `trigger-time.sh` -> `trigger-deploy.sh staging ghcr.io/getbauherr/bauherr:sha-<sha>` -> `wait-health.sh $BAUHERR_STAGING_URL commit <sha7> 15 $TRIGGERED_AT`; environment `staging` |
| cut-rc.yml | dispatch (input bump patch\|minor\|major, default minor), main only | job `eval-intake` (needs secrets `BAUHERR_EVAL_GATEWAY_URL/KEY`, var `BAUHERR_EVAL_MODEL`; `bun run --filter server eval:intake`, exit 0 pass, 1 fail, 2 error) gates job `cut`: `rc-tags.sh next`, tag + push, `gh workflow run release.yml --ref <tag>` (tags pushed with GITHUB_TOKEN trigger nothing), generate-notes, create/update draft GitHub Release `vX.Y.Z` with note header `Release candidate <tag> (image ghcr.io/getbauherr/bauherr:<ver>). Promote it with the "promote" workflow.`. Group `release-cut` no cancel |
| promote.yml | dispatch (input rc optional), main only | `rc-tags.sh promote`, tag final on `rc^{commit}`, push, start release.yml |
| release.yml | push tag `v*` or dispatch on tag | `version` (tag commit must be ancestor of origin/main; tag `^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$`; outputs version, built=`%Y-%m-%dT%H:%MZ`, prerelease = version contains `-`) -> `build` matrix amd64 `ubuntu-latest`, arm64 `ubuntu-24.04-arm` (push-by-digest, build-args VERSION, REVISION=sha, BUILD_DATE; OCI labels source/version; env `release`) -> `image` (imagetools create `:<version>` plus `:latest` when not prerelease) -> `npm` (setup-node 24, npm >=11.5.1, `bun install --frozen-lockfile --ignore-scripts --filter bauherr`, `npm version $VERSION --no-git-tag-version`, build, `npm stage publish . --provenance --access public --tag next\|latest`, OIDC trusted publishing bound to file name release.yml, `id-token: write`, no NODE_AUTH_TOKEN) -> `release` (final only: publish draft GitHub Release `draft=false make_latest=true`, never creates one). Group `release-<ref>` |
| deploy.yml | dispatch on a tag, input version | group `deploy-production`; env `production`; checks: ref is a tag, equals `v<input>`, semver regex, tag commit ancestor of origin/main; waits up to 120 x 15 s for `docker buildx imagetools inspect ghcr.io/getbauherr/bauherr:<ver>` (starts release.yml after 180 s if no run exists for the tag); `trigger-time` -> `trigger-deploy production <ver>` -> `wait-health $BAUHERR_PRODUCTION_URL version <ver> 20 $TRIGGERED_AT`. Started by the Bauherr product's own Release button (`--ref vX.Y.Z`) |
| production.yml | `issues: labeled` `bauherr:approved:production` (non-PR issues) | job-level group `production-<issue>`; sender needs repo permission write\|admin; `merged-sha.sh`; sha must be ancestor of origin/main; report check `production` on sha (always). Publishes nothing: ships with next RC/promote. Scripts copied from main before checkout of the sha |
| site.yml | PR/push on docs paths, dispatch | `uv sync --frozen --no-dev`, `uv run zensical build --strict` in docs/site |

Release/versioning: semver git tags `vX.Y.Z-rc.N` (RC) then `vX.Y.Z` (promote re-tags the RC commit; image is rebuilt, not retagged). Image tags `:X.Y.Z[-rc.N]`, `:latest` (final only), `:dev`, `:sha-<full sha>`. npm dist-tag `next` (RC) / `latest`. `apps/server/package.json` version `0.1.0-rc.1` is not release-driven; CLI `package.json` is overwritten by `npm version` at publish; runtime version comes from `BAUHERR_VERSION` build-arg. CLI-installed compose pins `ghcr.io/getbauherr/bauherr:<cli version>`.

Playwright projects (`playwright.config.ts`): workers `E2E_WORKERS` (1), retries `E2E_RETRIES` (0), expect timeout 15 s, baseURL `BASE_URL`, screenshot on. Projects in order: `parallel` (all except forge-call counters and writer), `forge-calls` (`repo-files`, `requests-page`; depends on parallel), `forge-writes` (`ticket-relations`; depends on forge-calls). Without `E2E_EMAIL`+`E2E_PASSWORD_FILE` the 19 sign-in specs are ignored (a11y, admin-pages, gateway, memory, memory-editor, retro, people, repo-files, requests-page, requests-bauherr, perf, perf-load, product-owner, product-settings, selects, settings, shell, ticket-relations, workspace-delete). `perf.spec` runs only with `E2E_FAKE_FORGE`, else `perf-load.spec`. `grepInvert`: `@fake-forge` unless E2E_FAKE_FORGE; `@admin-disabled` if `E2E_ADMIN_ENABLED=1` else `@admin-enabled`; `@oidc` unless `E2E_OIDC`.

### 3.6 Structural / lint rules that encode product rules (Rust needs an equivalent each)

| Rule (eslint.config.mjs) | Product rule | Rust equivalent suggestion |
|---|---|---|
| Layering: `src/lib` never imports `core`/`modules`; `core` never imports `modules`; `core` and `modules` import `lib` only via `LIB_ALLOWLIST` = secrets, connection, adapters, people, person, gateway, path-sets, knowledge, db-pool; modules never import each other (module names read from `src/modules/*` dirs) | engine is pure, modules are plug-ins talking to core only | workspace crates with Cargo dependency edges (lib <- core <- modules, none sideways) + `cargo deny`/`cargo-modules` check in CI |
| Forge write boundary: only `src/core/forge/**` may import `GithubBackend`, `GitlabBackend`, `FakeBackend` from `@bauherr/adapters` or `backendFor` from `lib/adapters`; others get read-only forge type. `forge-write-imports.test.ts` has a legacy-reader allowlist that must stay honest | every forge write goes through one audited gate | writable backend types in a crate/module with private constructors; read-only trait for the rest |
| core/modules syntax bans: `process.env` (read settings once in lib, pass in), `setTimeout/setInterval/setImmediate` incl. via globalThis (a run ends and never waits: follow-ups are jobs or a Question card), bare `fetch` or `globalThis.fetch` (forge only via core/forge, gateway only via lib/gateway), bulk `payload.update/delete` with `where` (change one record by id via the record store which declares its written fields) | engine is deterministic, I/O only at edges, no bulk writes | clippy `disallowed_methods` (`std::env::var`, `tokio::time::sleep`, `reqwest::Client` constructors) in core crates; record store API takes id only |
| everywhere: no `as never`, no cast through `unknown`, no `Record<string, any>`, no `describe/it/test .skip/.only/.todo` | types must be real; no parked tests | `#![forbid(unsafe_code)]`, clippy `deny(clippy::...)`; forbid `#[ignore]` via CI grep |
| UI (`app/(app)`, excluding components/ui and components/assistant-ui): no raw `button input select textarea dialog table` JSX (use shadcn); no `@radix-ui/*` imports outside components/ui | UI consistency | stays JS: keep ESLint for the SPA only (own package.json) |
| Size: `max-lines` 300 (skip blanks), `max-lines-per-function` 60, `max-len` 120, `complexity` 10 (tests: function-length off; components/ui: max-len off; migrations: size off). `scripts/measure-limits.mjs` explores tighter limits | small units | clippy `cognitive_complexity`, `too_many_lines` (60), rustfmt `max_width=120`; file-length check script |
| `@typescript-eslint/no-explicit-any`, recommendedTypeChecked, `ban-ts-comment` needs 10+ char description, `reportUnusedDisableDirectives: error` | - | `#![deny(warnings)]`, `clippy::pedantic` subset, `#[allow]` needs `reason = ".."` (clippy `allow_attributes_without_reason`) |
| Suppression ceiling: `eslint-suppressions.json` `{}`, `.ceiling.json` count 0 (never grows); `lint-rules.test.ts`: every restriction message names the fix; suppressions file has no src/core or src/modules entry | zero tolerated debt | `clippy::allow_attributes` ceiling grep test |
| No code comments (`pack/rules/no-comments.md`; `apps/server/tests/no-comments.test.ts`). Allowed: tool directives (`@ts-expect-error`, `@ts-nocheck`, `/// <reference`, `#!`, `eslint-disable* -- reason`, c8/istanbul ignore, webpackChunkName, @vite-ignore), license headers, JSDoc on exported decls in packages/cli/src and packages/adapters/src, links to external dependency issues explaining a workaround. Trailing comments included. (Note: repo files in this scope violate it heavily in yml/sh/mjs; rule covers only `**/*.ts,tsx,mts` under apps/ packages/) | reason encoded in names/types/tests | Rust: allow `///` docs on pub items only if desired; or keep rule via test scanning `//` comments with an allowlist; decide, pack text must be updated either way |
| Forbidden names (`BAUHERR_FORBIDDEN_NAMES` secret, `tests/forbidden-names.test.ts`, `helpers/forbidden-names.ts`): no tracked file names a real installation (skipped loudly when var unset) | repo is open source, no customer names | keep as CI step (`git ls-files` grep) |
| Fake-forge guard (3.3) | test doubles never in production | cargo feature |
| `design:check`: `DESIGN.md` front matter + tables must equal `docs/design/tokens.json` (colors light/dark, spacing, rounded, typography, motion tables; component refs resolve); `tokens.ts` generates `src/app/(app)/tokens.css` + `typography.css` (prebuild/predev/pretest); `bunx design.md lint DESIGN.md` (`@google/design.md` 0.4.0) | design tokens single source | stays JS-side script (SPA build step) |
| `a11y:coverage`: every `page.tsx` route (route groups `(x)` stripped) must be listed in `e2e/a11y.spec.ts` (or imported helper) `'/path':` keys or in `a11y-exceptions.ts` (`/admin/[[...segments]]` Payload admin, `/runs/[id]` redirect); stale entries also fail | every page axe-scanned | SPA route table vs spec list; Payload admin entry disappears |
| `registry:check`: `registry.lock.json` must list every file in `components/ui` and `components/assistant-ui/elements` with `source` shadcn\|assistant-ui\|local, `registry` name unless local; stale entries fail | vendored UI provenance | stays with SPA |
| `gen:migrations`: `src/migrations/*.ts` names must match `^\d{8}_\d{6}_[a-z0-9_]+\.ts$`, no duplicates; writes `index.ts` array `{up,down,name}` sorted. `migrations-*.test.ts` pin history/drop rules. | ordered, unique, immutable migrations (applied migrations stay byte-identical) | `sqlx::migrate!` with `YYYYMMDDHHMMSS_slug.sql`; CI check no edits to applied files (hash) |
| e2e conventions (`e2e-conventions.test.ts`): specs never read `E2E_EMAIL` (use `e2e/user.ts`); a spec that signs out uses `signout-*`/draft-owner user; no `/api` call via `page.request`; no fixed waits (`waitForTimeout`) | stable e2e | stays with e2e |
| Isolation: `e2e-isolation.sh` (each spec alone on fresh DB + all in reverse order), `isolation.test.ts`, `mock-isolation-a/b.test.ts` | no inter-spec/test dependencies | keep script |
| Test DB hygiene: `no-hardcoded-test-db.test.ts` (only `helpers/test-db.ts` names/creates test DBs; suffix from `BAUHERR_TEST_DB_SUFFIX` / CI / repo root), `scripts/test.ts` (template DB `BAUHERR_TEST_TEMPLATE_DB`, suffix `<pid>_<hex4>`, two runs: non-ui, ui with happy-dom preload; drops run DBs after) | parallel-safe test DBs | `sqlx::test` / per-test template DB |
| Tests leave working tree clean (CI step) | tests write nothing tracked | keep |

### 3.7 apps/server/scripts

| Script | package.json name | Behaviour |
|---|---|---|
| gen-migrations.ts | `gen:migrations` (pre-dev/build/typecheck/test, CI) | see 3.6 |
| tokens.ts, design-tokens.ts, design-md.ts | `tokens`, `design:check` | see 3.6 |
| a11y-coverage.ts, a11y-exceptions.ts | `a11y:coverage` | see 3.6 |
| registry-lock.ts | `registry:check` | see 3.6 |
| test.ts | `test` | spawns `bun test --parallel` twice (non-ui, ui) passing extra argv; exit 0 only if both 0; sets template DB env |
| eval-intake.ts | `eval:intake` | Intake quality gate before every RC: for each `CASES` (src/modules/intake/eval/cases) builds a ContextPack (stage intake, role builder, tier from `tierFor('builder')`, skill from `skillFor('intake','builder')`, facts missing/similar/rounds), runs `execute()` of `@bauherr/runner` (read-only, writable `.bauherr/`, `MAX_TURNS`, `MAX_BUDGET_USD`, `TIMEOUT_MS` from jobs/runner/deps, gateway url/key from env), reads result via `readResult`, one fix turn (`FIX_PROMPT`) on schema problems (`settle`), `evaluateIntake` compares to expected. Env: `BAUHERR_EVAL_GATEWAY_URL`, `BAUHERR_EVAL_GATEWAY_KEY`, `BAUHERR_EVAL_MODEL`. Exit 0 pass / 1 fail / 2 error. Prints `result.lines` |
| seed-workspace0.ts | `seed` | idempotent first install: env `BAUHERR_ADMIN_EMAIL`, `BAUHERR_ADMIN_PASSWORD[_FILE]`, `ANTHROPIC_API_KEY[_FILE]`, `GITHUB_TOKEN`. Ensure `bauherren` user (role `admin`, password updated every run); workspace slug `getbauherr`; if gateway enabled `ensureSessionKey({id,slug,budgetUsd30d})`; connections `github` (kind github, config {}, secret token, capabilities `{attachments:false,nativeSubTickets:true,nativeBlocking:true,webhooks:false}`) and `anthropic` (kind `llm-provider`, config `{provider:'anthropic'}`, secret key); product `bauherr` (`productionGate:true`); repository `getbauherr/bauherr`; ticket_source (repo, product, connection) |
| seed-e2e.ts + seed-{bulk,connect,board-lanes,board-relations,handover,insights,memory-editor,readiness,releases-check,requests,requests-list,requests-switch,retro,someday,stages,ticket-relations}.ts | `seed:e2e` | e2e fixture world, idempotent per workspace slug (acme, zeta, settingsco, hooks, factory, tickets, connect, bulk(2806 tickets), someday, relations, lanes, memedit, readiness, relcheck, requests, request-list, request-switch, handover, stages, insights, relbox, retro). Needs `E2E_EMAIL`, `E2E_PASSWORD_FILE`. Uses Payload local API with `overrideAccess`, raw SQL on tables listed in 4, and test harness (`tests/core/{db,harness,scenario,grill-scenario,mockup-scenario,ticket-scenario}`: `engineOn`, `seedScenario` with 16 named scenario tickets, `claimReview`, `connectSessions`) |
| e2e-oidc.sh | CI | starts `e2e/fake-oidc.ts` on :4010 and second server `next start -p 3001` with OIDC env (`OIDC_ISSUER=http://localhost:4010`, `OIDC_CLIENT_ID=bauherr`, `PUBLIC_URL=http://localhost:3001`, `OIDC_ROLE_CLAIM=resource_access.bauherr.roles`, `OIDC_PRODUCT_OWNER_ROLE=product-owner`, `BAUHERR_E2E_OIDC_INSECURE=1`, `BAUHERR_TEST_SCHEMA_READY=1`, random client secret) and waits for discovery + `/login` |
| e2e-burnin.sh, e2e-isolation.sh | CI / manual | see 3.5, 3.6; they kill `next start`/`next-server` and ports 3000/3001/4010 (Next-specific) |
| jobs-runs.ts, reclaim-orphans.ts | `jobs`, `jobs:poll` | out of this scope; entry points the compose worker/poller call: worker = pool `startPool({max: maxRuns(), intervalMs: 5000, runOne})`, SIGTERM/SIGINT graceful `pool.stop()`; poller first `reclaimStaleJobs(payload, now, 0)` (log `reclaimed N orphaned scheduled job(s)`, never fails) then Payload job runner cron every 5 s with `--handle-schedules --queue poll` |

Githooks: pre-commit = eslint (`--no-warn-ignored`) on staged `*.ts *.tsx *.mts`; pre-push = `bun run typecheck` then `bun run lint`, print output and exit 1 on failure; both no-op if `$CI` is set. Installed by root `prepare` (`git config core.hooksPath .githooks` unless CI).

## 4. Persisted data touched by this area

Only seed/e2e scripts and the installer write data; no runtime logic. Tables/collections written (raw SQL names in snake_case; Payload collections in quotes):

| Table / collection | Fields written (seed) |
|---|---|
| `bauherren` (users) | email, password, role (`admin`, `bauherr`, `product-owner`), tenants[{tenant}], assignments[{workspace, scope:'products', products[]}], githubLogin, oidcSubject |
| `workspaces` | name, slug, budgetUsd30d (read) |
| `connections` | name, kind (`github`,`gitlab`,`llm-provider`), config (json; gitlab `{baseUrl}`), secret (encrypted via ENCRYPTION_KEY), webhookSecret, webhookDeliveredAt, capabilities json, workspace |
| `products` | name, slug, workspace, state (`active`), stagingUrl, pathSets, riskAreas, backlogBriefLimit, productionGate, requiredChecks, connected_at |
| `repositories` | fullName, product, workspace |
| `ticket_sources` | repo, product, connection, cursor, workspace, imported_at, last_polled_at, last_error, default_branch, branch_protected (`yes`/`unknown`), required_check_names jsonb, has_agents_file, issue_form_count, facts_at, release_facts jsonb {stagingWorkflow, productionWorkflow, versionInput, stagingAddress, commitEndpoint, lastVersion, canWrite} |
| `mirror_items` | workspace, source, product, repo, number, kind (`issue`,`pr`), title, body, state, author, author_trusted, author_is_bot, labels, assignees, url, forge_created_at, forge_updated_at, head_sha, head_ref, closes, draft, synced_at |
| `mirror_checks` | workspace, item, sha, name, status, conclusion |
| `records` | workspace_id, product_id, source_forge/repo/number, stage (intake brief build verify ship done), waiting_on (nobody agents reporter owner author), card jsonb `{card,reason,options,seq}`, data jsonb `{type, source{forge,repo,number,reporter,external,backlog}, plan.steps}`, rank |
| `events` | workspace_id, record_id, type (`intake.accepted`, `brief.submitted`, `brief.approved{by}`, `build.submitted`, `verify.passed`, `verify.changes`, `ship.merged`, `result.accepted`, `result.sent-back{note}`), actor, data jsonb, created_at |
| `stage_runs` | workspace_id, record_id, stage, role, status (`queued`,`claimed`,`submitted`), fingerprint, attempt, steps jsonb, cost_usd, cost_source (`gateway`), started_at, finished_at |
| `ticket_relations` | workspace_id, from_item_id, to_item_id, type (`blocks`,`part-of`,`relates-to`) |
| `memory_document_versions` | workspace_id, product_id, scope (`factory`,`product`), body, author, reason (`edited`,`retro`), created_at |
| `repo_instruction_files` | workspace_id, product_id, repo, path, lines, chars, commit, synced_at |
| `instance_state` | key (`risk-suggestions:<source>`), value jsonb |
| `human_touches` | kind, actor, at, workspace |
| retro tables via `core/retro/store` (`createRetro`, `addMessage`, `saveAgreed`) | label, createdBy, opening, messages, agreed ids |
| index `LIVE_RUN_INDEX` (migration `20261119_140000_stage_runs`) executed by seed-e2e | live-run unique index on stage_runs |
| gateway DB `gateway` (separate DB, agentgateway-owned) | `request_logs` with `agentgateway_user` (must equal the key name; `standardAttributes.user` expression in config), accessLog `add` fields: run, stage, product, ticket, session, role, client (from request headers `x-bauherr-run|stage|product|ticket|session|role|client`, client falls back to `user-agent`); metrics field `user_id: apiKey.user` |

Gateway config invariants (`deploy/gateway/config.yaml.tmpl`): `config.adminAddr 0.0.0.0:15000` (never publish); `storage.mode: hybrid` (keys in gateway DB, models in config); gateway listens port 4000; `llm.policies.apiKey.mode: strict`; key lookup expression `coalesce(x-agw-key, x-api-key, x-goog-api-key, authorization.stripPrefix("Bearer "))`; model entries `sub/*` and `claude-*` use Anthropic **passthrough** auth from the caller's `authorization: Bearer`, allowed only when `apiKey.kind == "owner-session"` (never stored; `database.llm: metadata`); every entry removes `x-agw-key`, `x-api-key`, `x-goog-api-key` before upstream; `sub/*` strips prefix via `transformation.model`; Bauherr owns only `ws-<slug>/*` model entries (written by `lib/gateway.ts`); catalogs loaded from `/gateway/catalogs/*.json` (anthropic listed in config; greenpt catalog is copied and referenced by provider files at runtime). `standardAttributes.user` expression: `coalesce(apiKey["agentgateway.dev/owner"], apiKey.user, apiKey.name, apiKey.owner, jwt.sub, jwt.email, basicAuth.username, source.identity.namespace + "/" + source.identity.serviceAccount, source.subjectCn, null)` (the 1.7 default restored for 1.8).

## 5. Config (env vars read in this area)

| Var | Where | Default / meaning |
|---|---|---|
| `PORT`, `GATEWAY_PORT`, `PUBLIC_URL`, `COMPOSE_PROJECT_NAME` | installed `.env` | 3000 / 4000 / `http://localhost:<port>` / derived |
| `PAYLOAD_SECRET`, `ENCRYPTION_KEY` | installed `.env` (from `_FILE` in dev compose) | 32 random bytes hex; ENCRYPTION_KEY encrypts connection secrets: losing it loses all stored credentials |
| `BAUHERR_VERSION`, `BAUHERR_REVISION`, `BAUHERR_BUILD_DATE` | build ARG + ENV | `dev`, empty, empty; `/api/health` + UI version |
| `BAUHERR_TEST_BUILD` | build-time inline | `1` allows fake forge |
| `BAUHERR_E2E_FAKE_FORGE`, `E2E_FAKE_FORGE` | runtime / playwright | fake forge |
| `BAUHERR_ENABLE_ADMIN`, `E2E_ADMIN_ENABLED` | runtime / playwright | Payload admin UI on (a11y exception for `/admin`) |
| `BAUHERR_MAX_RUNS` | worker | 2 |
| `BAUHERR_PRICES_REFRESH`, `BAUHERR_PRICES_URL` | server | daily price refresh on; `0` off |
| `LOGIN_IP_MAX_ATTEMPTS`, `TRUSTED_PROXY_HOPS`, `DATABASE_POOL_MAX`, `DATABASE_POOL_TIMEOUT_MS`, `LOG_LEVEL` | server | per compose (20, 10000) |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET`, `OIDC_ROLE_CLAIM`, `OIDC_PRODUCT_OWNER_ROLE`, `BAUHERR_E2E_OIDC_INSECURE` | server | optional SSO |
| `GATEWAY_URL`, `GATEWAY_ADMIN_URL`, `GATEWAY_DATABASE_URL`, `GATEWAY_CONFIG_DIR`, `GATEWAY_PUBLIC_URL` | server, init | see 3.1 |
| `BAUHERR_TEST_DB_SUFFIX`, `BAUHERR_TEST_TEMPLATE_DB`, `BAUHERR_TEST_SCHEMA_READY`, `BAUHERR_FORBIDDEN_NAMES` | tests/CI | see 3.6 |
| `E2E_EMAIL`, `E2E_PASSWORD_FILE`, `E2E_WORKERS`, `E2E_RETRIES`, `E2E_OIDC`, `BASE_URL`, `E2E_DB_RESET`, `E2E_DOCKER_NET`, `E2E_BASE_URL` | e2e | see 3.5 |
| `BAUHERR_ADMIN_EMAIL`, `BAUHERR_ADMIN_PASSWORD[_FILE]`, `ANTHROPIC_API_KEY[_FILE]`, `GITHUB_TOKEN` | `seed` | required |
| `BAUHERR_EVAL_GATEWAY_URL|KEY|MODEL` | `eval:intake` | CI secrets/vars |
| `DEPLOY_TRIGGER_URL` (var), `DEPLOY_TRIGGER_TOKEN` (secret), `BAUHERR_STAGING_URL`, `BAUHERR_PRODUCTION_URL` (vars) | deploy workflows | operator pipeline |
| GitHub: environments `release`, `production`, `staging`; label `bauherr:approved:production`; PR head branch pattern `bauherr/<issue>-*` | workflows | product conventions the server also uses (labels/branch names live in server/adapters areas) |

## 6. Coupling to replace

| Coupling | Replace with |
|---|---|
| bun (1.4.5 pinned, workspaces, `bun test`, `bun run --filter`, `bunx`) and node 24 in Dockerfile, CI, hooks, package scripts | cargo workspace, `cargo test`, `cargo nextest`; Dockerfile multi-stage (cargo-chef or `--mount=type=cache`), distroless/debian-slim runtime; keep a small node/bun stage only for the SPA build (`vite build`) |
| Next.js (`next build/start/dev`, `.next/cache`, `next-server` process kill in e2e scripts, `BAUHERR_TEST_BUILD` inlined by Next) | one Rust binary serving SPA static files + JSON API; test build = cargo feature; e2e scripts kill by pid/port only |
| Payload (`payload jobs:run`, `payload migrate`, `payload generate:importmap`, `payload.config`, local API in seeds, generated migrations index) | sqlx migrations + a Rust job loop (5 s cadence, orphan reclaim at start); seeds become `bauherr seed [--e2e]` subcommands over SQL/repository layer |
| `tsx`, TS scripts under apps/server/scripts | Rust xtask or subcommands; design/a11y/registry/tokens scripts stay as JS tooling inside the SPA package (they only inspect SPA sources + docs) |
| CLI compose rewrite by regexp on compose.yaml | ship a separate `deploy/compose.install.yaml` template (no regex surgery), or `bauherr init` generates it with a typed template |
| CLI is an npm package invoked by npx | choose: keep a thin npm wrapper that downloads the Rust binary (npm trusted publishing flow stays), or ship the CLI inside the image (`docker run ... init`) and static binaries via GitHub Releases; `cli-smoke` job must still cover first-run |
| `docker compose` shell-out, `docker info` probes, `xdg-open` | keep (no Rust-native compose); use `std::process::Command` |
| Image-baked unprivileged user pool (32 users) used by runner (`packages/runner/src/identity.ts`) | same or namespaces; worker caps (CHOWN, DAC_OVERRIDE, FOWNER, SETUID, SETGID) are what the setuid drop needs |
| Healthchecks `node -e fetch(...)`, `pgrep -f jobs-runs`, `pgrep -f jobs:run` | `bauherr healthcheck` subcommand (HTTP GET /login) and a worker heartbeat (pgrep by script name will not survive a single binary; use `/proc` match on subcommand or a DB heartbeat) |
| agentgateway (external binary, Rust itself) stays; `lib/gateway.ts` (server area) writes `/gateway/providers`, `llm.models`, session keys | unchanged contract |
| GitHub-hosted: `ghcr.io/getbauherr/bauherr`, npm `bauherr`, Playwright image v1.64.1-noble, GitHub App checks API (`check-runs`: `staging`, `production`, `e2e-flaky (shard N)`) | unchanged |

Who calls whom: CI -> scripts -> `/api/health` (server) ; compose worker/poller -> `scripts/jobs-*.ts` (jobs area); `cli seed` -> `scripts/seed-workspace0.ts` -> `lib/gateway`; `eval:intake` -> `modules/intake/eval`, `jobs/runner/workdir`, `@bauherr/runner`; seed-e2e -> `tests/core/*` harness (so the Rust port needs an in-binary scenario builder or SQL fixtures for e2e); pack files -> loaded by `lean.ts` (`skillFor`, `tierFor`) in server.

## 7. Reduce candidates

| Candidate | Evidence | Conf |
|---|---|---|
| `yaml` dep in packages/cli | `grep -r "yaml" packages/cli/src` only matches the filename regexps in lint.ts; no import | high |
| `pack/skills/request.md` not listed in `pack.yaml` skills | pack.yaml lists intake, brief, build, review, verify, retro only; request chat prompt is read elsewhere (server `request-model`) | medium: check loader before deleting |
| `.cursor`/`CLAUDE.md` style instruction-file fixtures in seed-memory-editor | test fixture only | low |
| 20 `seed-*.ts` fixture scripts (about 1,700 lines) used only by e2e | each only called from `seed-e2e.ts`; port e2e to SPA tests with a handful of fixtures; many exist for one spec each (`seed-releases-check` 17 lines, `seed-requests` 23) | medium |
| `e2e-isolation.sh` | not referenced by any workflow (only its own header); manual tool | medium |
| `scripts/measure-limits.mjs` | not referenced in package.json/CI; exploratory tool | high |
| `eslint-suppressions.json` + ceiling test | file is `{}` and ceiling `0`: mechanism with zero entries | medium (keep ceiling only if bulk suppression is used again) |
| `packages/cli` `up`-without-install auto-`init` and `seed` mounts (two flags) | convenience; low value vs docs | low |
| `db` host port stripping and container_name regex in `renderCompose` | exists only because installed compose is a regex rewrite of the dev compose | high (disappears with a dedicated install template) |
| Both `e2e` (prod image) and `e2e-fake` jobs duplicate Playwright setup; `cli-smoke` duplicates `e2e` startup | ci.yml 101-343 | medium |
| `packages/runner/tsconfig.build.json` / `tsconfig.test.json` pairs, `tsconfig.core.json` second typecheck pass | exist for TS strictness tiers; vanish with Rust | high |
| `production.yml`: publishes nothing, only a check run + summary | its own header says "Publishes no image: the change ships with the next release" | medium (the check `production` may be required by branch protection) |
| `deploy.yml` "start release.yml if tag push did not" after 180 s | cut-rc and promote already start release.yml via `gh workflow run` | low |
| `site.yml` | docs site, outside the Rust port | n/a (keep) |
| Playwright `signInSpecs` skip list when no credentials | local convenience only | low |
| `greenpt.json` ~35 models catalog, partly alias variants (`-caveman`, `-honey`, `-raw`) | catalogs copied to every install; could be fetched/optional | low |
| `apps/server/package.json` version `0.1.0-rc.1` | not used by release (`BAUHERR_VERSION` build arg) | high |
| Unused root Dockerfile comment-only and `.dockerignore` n/a | - | - |

## 8. Tests covering this area (checklist for the port)

packages/cli/test/cli.test.ts (run via `bun run --filter bauherr test`, which builds first):
- [ ] renderCompose: image `ghcr.io/getbauherr/bauherr:<ver>`; no `build: .`, `container_name`, host-port mappings other than `127.0.0.1:9090:`/`16686:` (monitoring leftovers in the regex), `_FILE: /run/secrets`, `${BAUHERR_VERSION`, `BAUHERR_REVISION`; contains `agentgateway:v1.8.1@sha256:`; `PAYLOAD_SECRET: ${PAYLOAD_SECRET:?`, `ENCRYPTION_KEY: ${ENCRYPTION_KEY:?`; app ports `["${PORT:-3000}:3000"]`; gateway ports `["127.0.0.1:${GATEWAY_PORT:-4000}:4000"]` (never 0.0.0.0, never unbound host); `GATEWAY_PORT: ${GATEWAY_PORT:-4000}`.
- [ ] writeProject: `.env` mode 600 and stays 600 after re-run even if user widened it; secrets 64 hex chars, distinct; re-run keeps secrets, COMPOSE_PROJECT_NAME, unknown keys (e.g. OIDC_ISSUER); updates PORT; GATEWAY_PORT kept; compose re-rendered with new version; `deploy/gateway/config.yaml.tmpl` and `deploy/db-init.sql` copied.
- [ ] Old install without GATEWAY_PORT gets default 4000 on re-render, keeps an edited 4010.
- [ ] preflight: busy gateway port message with `--gateway-port`; skipPort skips both; missing docker, unreachable daemon, missing compose v2, busy port messages; `portFree` true/false around a listener.
- [ ] projectName: `^bauherr-[0-9a-f]{6}$` for `/a/Bauherr`; differs per path.

packages/cli/test/lint.test.ts:
- [ ] clean pack + empty `stacks/` -> no findings.
- [ ] caps: 41-line role -> `roles/big.md:41` message; 4002-byte rule -> `:1` bytes message.
- [ ] missing cited path and broken relative link found; `docs/ui.md`, `.bauherr/plan.md`, `../../docs/spec.md` (outside pack) not flagged.
- [ ] `avoidTerms`: keeps `Project owner`, `Depends on`; drops `owner (bare)`, single words, parenthesised; matching ignores case and multiple spaces; `owner` alone not flagged.
- [ ] stack names found in core (`TypeScript`, `Next.js` but not `JavaScripty`), allowed under `stacks/`.
- [ ] `formatFindings` -> `file:line: msg`.

apps/server/tests (structural, this area's rules): `lint-rules.test.ts` (every restriction message names the fix; no suppressions for core/modules), `lint-ui-rules.test.ts` (raw button fails, components/ui exempt, Radix outside ui fails), `lint-suppression-ceiling.test.ts`, `no-comments.test.ts` (trailing comment found; eslint-disable needs description), `forge-write-imports.test.ts`, `forbidden-names.test.ts`, `fake-guard.test.ts` (only outside production or test build; throws in production without marker), `version.test.ts` (version/commit/build-date rendering: release shows version (+build day), dev shows `dev+<sha7>`, UTC build time fallback), `design-md.test.ts`, `design-contrast.test.ts`, `registry-lock.test.ts`, `migrations-*.test.ts` (history, drops, registry), `no-hardcoded-test-db.test.ts`, `test-db-prune.test.ts`, `deploy-scripts.test.ts` (`is-tip.sh` true/false; `trigger-time.sh` prints nothing when already on target, time otherwise, time when site silent), `wait-health-script.test.ts` (accepts target; rejects older process when `after` set; accepts newer), `e2e-flakes.test.ts` (one row per flaky test, describe-path titles, exit 0 without report), `e2e-conventions.test.ts`, `isolation.test.ts`, `mock-isolation-*.test.ts`, `gateway-config.test.ts`, `gateway-validate.integration.ts` (real binary), `intake-eval.test.ts`, `verify-skill.test.ts`, `docs-*.test.ts`, `health-route.test.ts` (health JSON shape).
e2e (apps/server/e2e): `a11y.spec.ts` (+ coverage script), plus 60 specs split in Playwright projects (3.5).

Checklist beyond tests: tag/RC math (`rc-tags.sh`) has no unit test; add one in the port (patch/minor/major from no tags, RC increment, promote refusals).

## 9. Gotchas and open questions

1. Single binary vs three processes: compose runs app/worker/poller from one image with different commands; health checks use `pgrep` on script names. Decide subcommands (`bauherr serve|worker|poll|healthcheck|seed|migrate`) and replace healthchecks.
2. `pack lint` forbids the word "Rust" (and TypeScript etc.) in the core pack; the pack (`no-comments.md` mentions `@ts-expect-error`, `apps/`, `packages/`; skills mention `bun`-free but `node --test`-like examples in seed) must be rewritten. Either move stack text under `pack/stacks/` or drop `Rust` from `STACK_TERMS` (the product is used by projects in any stack; the list names the stacks of the *customer* repo, so Rust being the factory's own language does not change that).
3. Installer compatibility: existing installs have `.env` with `PAYLOAD_SECRET`; keeping name vs renaming to `SECRET_KEY`. `ENCRYPTION_KEY` must be unchanged or all `connections.secret` values are lost. Decide secret derivation in the new schema (import step).
4. Image names/versions: first Rust release tag vs existing `v0.x` line; `latest` and npm dist-tags continue? `cli-smoke` assumes image tag = CLI version.
5. `cut-rc` is gated by a paid LLM eval (`eval:intake`) needing gateway secrets; port must keep a runnable eval (same CASES, same ContextPack construction) or the gate is lost. Open: port eval cases to Rust test or keep as TS script in tests dir.
6. Fake forge as a compile-time feature changes CI: e2e-fake needs a separate Rust build (feature on), prod-image check must prove the release build rejects the env. Build time of two Rust profiles in CI.
7. Postgres is not exposed to the dev compose host port in installs; CI uses `54330`. `DATABASE_URL` hard-coded credentials `bauherr:bauherr` in compose (db is internal only). Keep or generate a password in `init`.
8. Gateway DB (`gateway`) shares the Postgres server; `db-init.sql` only runs on a fresh data volume. Existing volumes need the DB created by the app (check in `lib/gateway.ts`).
9. Release builds natively on `ubuntu-24.04-arm` for arm64; Rust cross-compile or native both fine; cargo cache scope per arch (`gha` cache scope `release-<arch>`).
10. `CODEOWNERS` is a single owner; `production.yml` trusts repo permission `write|admin` of the label sender: product rule "owner approval = label", also enforced in server (other areas).
11. Several scripts depend on repo layout `apps/server/*` (e2e-*.sh, playwright config, a11y coverage reading `src/app` page.tsx). Layout of the new repo (`crates/*`, `web/`) must be decided before porting CI; list of paths in workflows to update: ci.yml, release.yml (`packages/cli`), staging.yml (Dockerfile sed anchor `^COPY \. \.$`), site.yml.
12. `.github/scripts` are copied from main before checking out another sha (`production`, `staging`): keep that pattern so a tag's own scripts cannot change the gate.
13. `wait-health.sh` compares `startedAt` strings lexicographically (ISO UTC, ms precision): the Rust `/api/health` must keep ISO-8601 UTC with identical format (`...T..:..:..sssZ`, same width) or `trigger-time.sh` output must adapt.
14. Open: does the port keep the `bauherr` npm package? The README promises `npx bauherr init`; users need Docker, not Node, so a downloadable static binary plus `curl | sh` could replace npm, but npm provenance publishing is an existing supply-chain control.
15. Open: e2e fixtures rely on Payload + TS test harness (`tests/core/scenario`); porting them is the largest hidden cost of this area (seed scripts import `src/core/*` directly). Choose: keep TS Playwright tests and seed through the HTTP API/SQL dump (`bauherr seed --e2e`), recommended.
