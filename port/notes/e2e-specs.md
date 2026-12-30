# e2e-specs

## Defects fixed

- `web/e2e/a11y.spec.ts`: Tab was pressed before the login form, the shell and the profile page rendered; each step waits for its element first.
- `web/e2e/admin-pages.spec.ts`: the Settings nav was read before the SPA rendered it.
- `web/e2e/admin-pages.spec.ts`: the Payload `/admin` tests replaced (below).
- `web/e2e/readiness.spec.ts`: `forgetRequiredChecks` called Payload REST and did nothing; it clears the checks in the Proof section and saves (`POST /api/settings/products/{id}/proof`).

## Next.js / Payload specifics ported

| Was | Now |
|---|---|
| `GET /admin` 307 to `/settings`, anonymous and Admin | signed-in `/admin` shows the not-found page |
| `POST /admin` with `next-action` | dropped: no server actions |
| `GET /api/bauherren/me` 200 | `/api/health` 200, `/api/me` 401 anonymous and 200 signed in |
| two `@admin-enabled` tests, `E2E_ADMIN_ENABLED`, `@admin-disabled` tag | dropped: the server has no admin switch (`config.rs`) |
| `PATCH /api/products/{id}` | the Proof form |
| `.exclude('nextjs-portal')` (a11y, memory editor) | removed |
| `apps/server/scripts/a11y-coverage.ts` over the Next page tree | `web/scripts/a11y-coverage.ts` over the `routes` of `web/src/router.tsx` (29 pages, 1 exception; the `/admin` exception is gone) |

`/api/conversations`, `/api/fake-forge`, `/mcp`, the alert webhook and the `bauherr-ws` cookie exist in the new stack and stay.

## CI (`.github/workflows/ci.yml`)

- `e2e`: `E2E_FAKE_FORGE=0`, 3 workers, no retries. Runs `perf.spec.ts`; no `@fake-forge` tests.
- `e2e-fake` (shards 1, 2): fake forge, 3 workers, 1 retry. Runs `perf-load.spec.ts`; flaky report (`.github/scripts/e2e-flakes.sh`, unchanged); burn-in of changed specs (`scripts/e2e-burnin.sh`).
- `web`: the a11y coverage step.

Difference to the old `e2e` job: it drove the production image; the release image has no `seed` subcommand, so both jobs run a debug build with `--features fake-forge`. The image boot and the missing `seed` stay checked by `smoke`. The workflow itself has not run.

`e2e-isolation.sh` is dropped: no workflow called it.

## Full runs (each project on a fresh database, `forge-*` with `--no-deps`)

| Run | parallel | forge-calls | forge-writes |
|---|---|---|---|
| 1 worker | 204 passed, 5 failed | 6 passed | 5 passed |
| 3 workers | 204 passed, 5 failed | 6 passed | 5 passed |
| 3 workers, no fake forge | 188 passed, 4 failed | 3 passed | no tests |

The failures are `ticket.spec.ts:120`, `:233`, `:248` (two widths) and, with the fake forge, `chat-behaviour.spec.ts:66` (other slices). While `parallel` fails, a whole run in CI skips `forge-calls` and `forge-writes`, and both `e2e` jobs stay red.
