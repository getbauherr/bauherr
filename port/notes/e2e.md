# e2e

The Playwright harness against the Rust server: `scripts/e2e.sh`, specs in `web/e2e/`, config `web/playwright.config.ts`.

## Defects fixed

- `crates/server/src/config.rs`: `BAUHERR_E2E_FAKE_FORGE=1` and `BAUHERR_E2E_OIDC_INSECURE=1` stopped the start (`invalid value '1'`); both read `1` as on now, as the old stack and the CI variables write them (`tests/wiring.rs`).
- `web/src/api/client.ts`: a 401 on `/` went to `/login?next=%2F`; the start page goes to the bare `/login` as before (`web/tests/api-client.test.ts`).
