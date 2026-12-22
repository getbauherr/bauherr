# readiness-releases, step 1: readiness

Code: `crates/server/src/readiness/` (was `readiness.rs`). Tests: `crates/server/tests/readiness_{pure,refresh,not_started,tickets}.rs`, harness `tests/readiness_support/`.

## Public API (`bauherr_server::readiness`)

- `load_facts(conn, &FactsFilter{workspace, product, now}) -> Option<Loaded{facts, checked_at, repo}>`; `readiness(conn, &filter) -> Option<ReadinessView>` (Serialize, camelCase, `items[].ticket`, `heldUp`, `release`); `find_finding(conn, &filter, CheckId)`; `release_state_of(mode, &findings)`. `releaseBlockedOf` is not ported (tests only): `release_state_of(..).blocked` on `load_facts` does it.
- `refresh_readiness(&Refresh{pool, forges, neighbours, release_state, clock}, only: Option<(workspace, product)>) -> Refreshed{checked, errors}`. `ReleaseStateRefresh` is the trait the releases step implements (`refreshReleaseState`).
- `save_risk_suggestions(conn, source, paths)` has the signature of `mirror::Neighbours::save_risk_suggestions`; `suggest_risk_areas`, `save_suggestions`.
- `save_last_check` / `load_last_check` (`instance_state` `readiness-check:<source>`).
- `read_release_facts(repo, forge)`, `refresh_release_facts(db, source, repo, forge)`, `workflow::workflow_of(path, source, branch)`. Semver helpers stay in `bauherr_core::readiness`.
- `load_not_started(conn, &NotStartedFilter)`, `recent_pulls`, `NotStarted`, `NotStartedCause` (same ts-rs names as the borrowed copies), `opened_tickets`, `open_ticket_of`, `readiness_reference`, `product_of_record`, `open_readiness_ticket(pool, writer, person, workspace, product, check, now)`.
- `ReadinessError`: `Invalid` (core `ReadinessInvalid`), `NotAllowed`, `Write`, `Db`.

## Deviations

- `load_not_started` takes `&NotStartedFilter` (as the views copy); the `views/borrowed.rs` copy takes positional arguments: the caller in `views/ticket.rs` changes.
- `ReadinessView` and its `Finding`/`HeldUp` are plain Serialize, no ts-rs: the core readiness types have no TS derive and `web/src/core/readiness/*.ts` holds the hand-written types.
- `waited_minutes` floors (`div_euclid`) like `Math.floor`; the `views/not_started.rs` copy truncated.
- `refresh_readiness` returns `sqlx::Result`: a database error ends the run, as the TypeScript threw.
- The forge call of `open_readiness_ticket` still runs inside the transaction that holds the advisory lock (the TypeScript did); the facts are read on a second pool connection first.
- Not ported: `readinessTask` (`check-readiness` handler: see Needs), `releaseBlockedOf`, `findingOf`'s separate load for `proposedChange` (callers use `find_finding` + core `proposed_change`).
- Tests of `readiness-flow` that need intake or the engine (`enterIssues`, `ticket()` view, hold strip) are covered at their seams: the record is inserted with `source.readiness`, the hold strip by `load_not_started`.

## Defects

| Where | What | Suggested fix |
|---|---|---|
| `load.rs` (TS `load.ts`) | Only the first ticket source of a Product (`ORDER BY id LIMIT 1`) is read | Read all sources, or forbid a second one |
| `workflow.rs` (TS `jobRunsOnDefault`) | A GitLab rule counts for the default branch when its `if` merely contains the branch name (`$X != "main"` counts) | Parse the condition |
| `workflow.rs` | `branches: [release/*]` matches only by literal equality, `*` or `**` | Use a glob |
| `ticket.rs` | Network call under the advisory lock and an open transaction | Reserve with the `reference`, call outside the lock |
| `release_facts.rs` | A staging deployment with an empty `url` counts as an address but the commit endpoint is not probed | Treat an empty url as none |

## Reduce later

- `tickets.rs` keeps `readiness-tickets:<product>`, `suggest.rs` `risk-suggestions:<source>` and `last_check.rs` `readiness-check:<source>` in `instance_state` (schema.md keeps it key-value).
- `views/not_started.rs` and the readiness part of `views/borrowed.rs` are now copies.

## Needs

| Change | File |
|---|---|
| `Neighbours::save_risk_suggestions` delegates to `readiness::save_risk_suggestions(conn, source, paths)` | wiring `Neighbours` impl |
| Replace `views::not_started` and `borrowed::{load_not_started, NotStarted, NotStartedCause, product_of_record}` by `readiness::{...}`; `holds.rs` and `ticket.rs` call `load_not_started(conn, &NotStartedFilter{..})` | `views/mod.rs`, `views/holds.rs`, `views/ticket.rs`, `views/borrowed.rs` |
| `GET /api/settings/products/{id}` (row 80): `readiness::readiness(conn, &FactsFilter{..})` into `ProductPageView.readiness` | `api/settings.rs`, `views/product_settings.rs` |
| Handler `check-readiness`: `refresh_readiness(&Refresh{..}, None)` | `jobs/handlers.rs` (`.register("check-readiness", ..)`) |
| Row 115 `POST .../readiness/check`: `refresh_readiness(&deps, Some((ws, product)))`; row 116: `open_readiness_ticket`; row 114: `find_finding` + core `proposed_change` + `setting_data` | `api/settings.rs` |
| Step 2 implements `ReleaseStateRefresh` (`refreshReleaseState`) and uses `release_state_of`, `load_facts`, `load_last_check`, `workflow_of`, core `highest_version` | `releases` |
