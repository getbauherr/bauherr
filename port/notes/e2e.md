# e2e

The Playwright harness against the Rust server: `scripts/e2e.sh`, specs in `web/e2e/`, config `web/playwright.config.ts`.

## Harness

- `scripts/e2e.sh [playwright args]`: empties the database, `bauherr migrate`, `bauherr seed e2e`, `bauherr serve` with the fake forge (`PORT` 3411), `bun web/e2e/fake-oidc.ts` (`FAKE_OIDC_PORT` 4411), a second `bauherr serve` with OIDC on (`E2E_OIDC_PORT` 3412), waits for `/api/health`, runs `bunx playwright test` in `web/`, stops the three processes by pid, exits with Playwright's status. Variables and defaults are in its header.
- Needs: the binary built with `--features fake-forge` (`BAUHERR_BIN`), `web/dist`, `psql` or `E2E_DB_RESET`, `openssl`, `curl`, `bun`, chromium of Playwright 1.64.1 (`cd web && bunx playwright install --with-deps chromium`).
- Keys, the OIDC client secret and a password (when `E2E_PASSWORD_FILE` is unset) are generated into `E2E_DIR`; the server log is `E2E_DIR/app.log`.
- No `bauherr worker` is started: no spec needed a background job.
- `perf.spec.ts` never runs with the fake forge (the config swaps it for `perf-load.spec.ts`); the two `@admin-enabled` tests are filtered out unless `E2E_ADMIN_ENABLED=1`.
- Projects `forge-calls` and `forge-writes` depend on `parallel` and are skipped while `parallel` has a failure; until it is green run them with `--project=<name> --no-deps`.

## Defects fixed

- `crates/server/src/config.rs`: `BAUHERR_E2E_FAKE_FORGE=1` and `BAUHERR_E2E_OIDC_INSECURE=1` stopped the start (`invalid value '1'`); both read `1` as on now, as the old stack and the CI variables write them (`tests/wiring.rs`).
- `web/src/api/client.ts`: a 401 on `/` went to `/login?next=%2F`; the start page goes to the bare `/login` as before (`web/tests/api-client.test.ts`).
- `crates/server/src/seed/scenario.rs`: the OIDC account was linked to the issuer `http://localhost:4010` whatever port the provider ran on, so sign-in answered `oidc-link`; `bauherr seed e2e` takes `OIDC_ISSUER` (default as before) and `scripts/e2e.sh` passes its own (`tests/seed_e2e.rs`).
- `crates/server/src/api/changes.rs` (new): `GET /api/changes` (api.md row 120) had no route, every poll of `AutoRefresh` answered 404 and no page refreshed on its own; the route serves `store::changes` (`tests/auth_matrix.rs`).
- `web/e2e/{admin-pages,product-owner,product-settings,request-story}.spec.ts`: asked for HTTP 404 of a page navigation, which the SPA answers with `index.html` and 200 (api.md 1.1); they check the not-found page instead (`web/e2e/not-found.ts`).
- `web/src/api/client.ts`: a decision still inside its undo window is sent on `pagehide`, and the browser dropped that `fetch` with the page, so the decision was lost on a reload or a direct navigation; a POST up to 16 KiB is sent with `keepalive` (`web/tests/api-client.test.ts`; `brief-chat.spec.ts:20`, `ticket.spec.ts:257`, `:302`).

## Full run

Workers 1, retries 0, each project on a fresh database (`parallel`, then `forge-calls` and `forge-writes` with `--no-deps`).

| Run | Files run | Tests | Passed | Failed | Skipped |
|---|---|---|---|---|---|
| First (before the last four fixes above) | 48 of 49 | 220 | 203 | 17 | 0 |
| Second (this branch) | 48 of 49 | 220 | 212 | 8 | 0 |

Of the 17 first failures, 9 are fixed above: `oidc:24` (issuer), `session-connect:13` (`/api/changes`), `admin-pages:63`, `product-owner:31`, `product-settings:77`, `request-story:47` (status 404), `brief-chat:20`, `ticket:257`, `ticket:302` (pending decision). `ticket:302` failed in the first full run and passed twice alone before the fix: the lost decision was a race.

## Failing spec files (second run)

| Spec file | Passed / failed | First failing assertion | Diagnosis |
|---|---|---|---|
| `a11y.spec.ts` | 55 / 1 | `:240` via `signInWithKeyboard` line 192: `getByLabel('Email')` `toBeFocused`, received `inactive` | Spec needs porting: the login form renders after the loader of `/api/auth/config`, the first Tab is pressed at `load`; wait for the field first. Not verified by a run |
| `admin-pages.spec.ts` | 2 / 2 | `:86` `GET /admin` expected 307, received 200 | Spec needs porting: Payload's `/admin`, a `next-action` post and `/api/bauherren/me` do not exist; delete the test and the two `@admin-enabled` ones, or assert the not-found page |
| | | `:136` `links.length` expected > 5, received 0 | Spec needs porting: `evaluateAll` reads the Settings nav before the SPA rendered it; wait for the first link |
| `chat-behaviour.spec.ts` | 2 / 1 | `:66` line 84: `[data-open-decision]:visible` expected not in viewport after five chat turns, received viewport ratio 1 | SPA defect (layout or scroll of the chat next to the open card); cause not determined |
| `ticket.spec.ts` | 16 / 4 | `:120` line 122: `getByText('Which storage should the export use?')` strict mode violation, 3 elements (section "The agent asks", the card heading, the Conversation log) | SPA or view defect: the question is on the page three times where the old page had it once; which of the three is new is not determined |
| | | `:233` heading `Where they differ after 2 review rounds` not found; `:248` (390 px, 1280 px) button `Answer` not found | Missing seed data: the old seed drove the engine with `caps.verifyRounds: 2` (`apps/server/tests/core/fixtures.ts` `CONFIG`), the Rust seed uses `CAPS.verify_rounds = 3`, so "Review rounds used up" (`seed/tickets/states.rs#verify_rounds`) and "Tag filter keeps failing" (`seed/scenario.rs#stuck_verify`) sit in Build round 3 waiting on agents instead of on the owner with the `verify-rounds` question |

## Seed coverage

Every spec that stood on one of the old seed scripts passes on `bauherr seed e2e` (board lanes and relations, bulk, connect, handover, insights, memory editor, readiness, releases check, requests, requests list and switch, retro, someday, stages, ticket relations, the factory scenario), with these gaps:

- The verify-rounds question of the two tickets above.
- The issues of the seeded tickets are not in the server's fake forge (the seed writes no forge, `seed/fake.rs#build` creates only the named repositories): about 16 warnings `a forge effect did not go out: no ticket 10xx` per run. No spec fails on it.

## Specs that pass but need porting

- `readiness.spec.ts#forgetRequiredChecks`: `PATCH /api/products/{id}` is Payload REST and answers 404 now; the test passes on the seeded state alone.
- `a11y.spec.ts`, `memory-editor.spec.ts`: `.exclude('nextjs-portal')` has nothing to exclude.
- `apps/server/scripts/a11y-coverage.ts` (CI step "Every page route is scanned") reads `apps/server/e2e/a11y.spec.ts` and the Next page tree; it needs a successor over `web/src/router.tsx` and `web/e2e`.

## Work packages

| Package | Scope | Files | Tests |
|---|---|---|---|
| 1 Seed | The `verify-rounds` question after two rounds for both tickets; the seeded tickets' issues in the shared fake forge | `crates/server/src/seed/{tickets/states.rs,scenario.rs,fake.rs,engine/}` | `ticket.spec.ts:233`, `:248` twice |
| 2 Ticket page | The agent question shown once; the Open chip and the card leaving the chat viewport | `web/src/components/ticket/`, the chat components, `crates/server/src/views/ticket*` if the view is the cause | `ticket.spec.ts:120`, `chat-behaviour.spec.ts:66` |
| 3 Spec porting | Wait for the SPA before reading it; drop the Payload tests; port `forgetRequiredChecks` and the a11y coverage script; decide on `perf.spec.ts` and on the smoke set of about 25 tests (DECISIONS, "Tests") | `web/e2e/{a11y,admin-pages,readiness,memory-editor}.spec.ts`, `web/scripts/` | `a11y.spec.ts:240`, `admin-pages.spec.ts:86`, `:136` |
| 4 CI and isolation | The workflow job; a run with `E2E_WORKERS=3` (accounts `-w1`, `-w2`), each file alone and in reverse order (successor of `e2e-isolation.sh`), the three projects in one run once `parallel` is green | `.github/workflows/`, `scripts/` | none failing |
