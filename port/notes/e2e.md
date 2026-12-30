# e2e

The Playwright harness against the Rust server: `scripts/e2e.sh`, specs in `web/e2e/`, config `web/playwright.config.ts`.

## Defects fixed

- `crates/server/src/config.rs`: `BAUHERR_E2E_FAKE_FORGE=1` and `BAUHERR_E2E_OIDC_INSECURE=1` stopped the start (`invalid value '1'`); both read `1` as on now, as the old stack and the CI variables write them (`tests/wiring.rs`).
- `web/src/api/client.ts`: a 401 on `/` went to `/login?next=%2F`; the start page goes to the bare `/login` as before (`web/tests/api-client.test.ts`).
- `crates/server/src/seed/scenario.rs`: the OIDC account was linked to the issuer `http://localhost:4010` whatever port the provider ran on, so sign-in answered `oidc-link`; `bauherr seed e2e` takes `OIDC_ISSUER` (default as before) and `scripts/e2e.sh` passes its own (`tests/seed_e2e.rs`).
- `crates/server/src/api/changes.rs` (new): `GET /api/changes` (api.md row 120) had no route, every poll of `AutoRefresh` answered 404 and no page refreshed on its own; the route serves `store::changes` (`tests/auth_matrix.rs`).
- `web/e2e/{admin-pages,product-owner,product-settings,request-story}.spec.ts`: asked for HTTP 404 of a page navigation, which the SPA answers with `index.html` and 200 (api.md 1.1); they check the not-found page instead (`web/e2e/not-found.ts`).
- `web/src/api/client.ts`: a decision still inside its undo window is sent on `pagehide`, and the browser dropped that `fetch` with the page, so the decision was lost on a reload or a direct navigation; a POST up to 16 KiB is sent with `keepalive` (`web/tests/api-client.test.ts`; `brief-chat.spec.ts:20`, `ticket.spec.ts:257`, `:302`).
