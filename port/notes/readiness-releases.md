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
- The forge call of `open_readiness_ticket` still runs inside the transaction that holds the advisory lock (the TypeScript did); the facts and the opened tickets are read on that same connection, so a press that holds the lock waits for no second connection of its own (the writer still takes its own).
- `workflow_of` reads a file through a counting visitor and refuses one that holds more than `MAX_VALUES` (100000) values once its aliases are written out, over all its documents: serde_yaml_ng copies every alias, the `yaml` package shared them and stopped at 100 alias uses. A tag on a value is dropped and of a key written twice the last one counts (as `yaml` did). A file with a syntax error is skipped whole; `yaml` kept what it could read of it.
- `open_readiness_ticket` answers `TargetNotFound`, `WrongItemKind` and `HeadMoved` of the writer as `ReadinessError::Invalid` with the writer's sentence (the TypeScript `WriteError` family); every other writer error stays `Write`.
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

# readiness-releases, step 2: releases

Code: `crates/server/src/releases/` (was `releases.rs`). Tests: `crates/server/tests/releases_{run,refusals,since,page,actions,notes}.rs`, rig `tests/releases_support/` (uses `readiness_support` and `writer_support`), two snapshots in `tests/snapshots/releases_*`.

## Public API (`bauherr_server::releases`)

- `Releaser::new(&AppState, ForgeWriter)`; `.ready(at)`, `.start(&StartInput{at, version, notes_link}) -> Option<ReleaseRun>`, `.advance(id)`, `.advance_running() -> usize` (the `advance-releases` schedule), `.answer(at, id, RunOption)`. `ReleaseError`: `Refused(sentence)`, `Write`, `Connect`, `NoRandom`, `Db`.
- api.md 2.8, all take `&Releaser` and answer `Result<_, ApiError>`: `releases_page_view(releaser, workspace, product: Option<i64>) -> ReleasesPageView{view, panel}` (row 65), `write_notes(releaser, at)` (66), `edit_note(.., NoteEditRequest)` (67), `add_note(.., NoteAddRequest)` (68), `remove_note(.., &NoteRef)` (69), `start_release(.., &ReleaseStartRequest, public_url)` (70), `answer_release(.., &ReleaseAnswerRequest)` (71). Writes answer `ActionResult{error?}`; a Product of another Workspace is `ApiError::NotFound`; a refused forge write is 502.
- `live_version_of(db, workspace, record_id) -> Option<LiveVersion>`: same signature and ts-rs name as the copy in `views/story_loads.rs`.
- `ReleaseStates(PgPool)` implements `readiness::ReleaseStateRefresh`; `read_release_state`, `refresh_release_state`, `checks_of`, `ReleaseState`.
- Reads without a forge call: `releases_page(conn, workspace, product)`, `partition`, `release_panel(conn, at, now)`, `run_view`, `ready_to_release(conn, at, now)`, `merged_tickets(db, source)`.
- Notes: `write_notes_for(pool, &dyn Llm, &NotesAt, &[MergedTicket])`, `read_notes`, `edit_item`, `add_item`, `remove_item`, `ticket_facts`, `UNRELEASED`.
- `run_store`: `create_run`, `claim`, `read_run` and the other row functions; `LEASE_MINUTES`, `DEPLOY_LIMIT_MINUTES`.

## Deviations

- The lease of `claim` is measured with the server clock, not SQL `now()`: same 2 minutes, testable with the fixed clock.
- A step fails on every error except `ProductObserving` (as the TypeScript): that includes a writer `Held`, a forge read error and a database error inside the step.
- A model error never surfaces: the plain notes stand in (as the TypeScript). Row 66 therefore never answers 502 for the model, though api.md lists it.
- Views are plain Serialize (the web types in `web/src/core/releases/*.ts` are hand-written); only `LiveVersion` derives ts-rs.
- Note ids are v4-UUID-shaped strings from one `getrandom` seed plus a counter: the crate has no `uuid`.
- `ActionResult` and the five request structs are defined in `releases/actions.rs`: the crate has no shared ones yet.
- `tag_sha` is asked only for a tag without a release: `Release.sha` is not optional in Rust.
- `ticket_facts` selects by `= ANY($1)` and drops the unused `t.title` column.
- No route and no job handler is registered here (see Needs).

## Defects

| Where | What | Suggested fix |
|---|---|---|
| `run_store.rs` `claim` | The 2-minute lease is the only guard between workers; a tick longer than that runs a step twice | Heartbeat, or `FOR UPDATE SKIP LOCKED` |
| `run.rs` `advance_running` | The first error ends the tick, later runs wait for the next one; a run whose claim another worker holds still counts as advanced. A running run of a Product that only observes fails every tick, so the runs after it, of any Workspace, do not advance until that Product is switched on or the run is gone | Collect errors per run; count only claimed runs |
| `notes_store.rs` `change`, `write_notes_for` | Notes are read, changed and written back without a lock: two edits at once keep only the later one | One transaction with `FOR UPDATE` on the notes row |
| `run.rs` `create` | The unreleased notes are rewritten before the run is created; a refused create leaves the regenerated notes | Write notes and run in one transaction |
| `steps.rs` `wait` | The 30 minutes count from the `at` of the deploy step; a deploy step that failed and was retried restarts the clock | Count from the first deploy start |
| `run.rs` `answer` | `check-again` keeps `link` and `at` of the failed step; an answer for a run that has not failed, or an unknown option, does nothing and says nothing | Clear them; answer a refusal |
| `run_store.rs` `create_run` | The notes copy is `ON CONFLICT DO NOTHING`: a version row left by an earlier attempt keeps its old notes | Overwrite |
| `view.rs` `source_of`, `run.rs` `place_of` | Only the first ticket source of a Product is released | As in step 1 |
| `ready.rs` | The proposal still names a next version (`v0.7.1`) while a run of `v0.7.0` is open | Propose nothing while a run is open |

## Dropped

- `advanceReleasesTask` (`job.ts`): the Payload task wrapper; `Releaser::advance_running` is what the handler calls.
- `createReleaser` and its dependency bag: `Releaser::new`.

## Reduce later

- Seven near-identical SELECTs on `product_releases` in `run_store.rs`.
- `ReleaseReady.tags`, `.sha`, `.since`, `.merged` overlap with `.tickets`.
- `get_repository` on every deploy tick only for the pipelines link.
- `view::source_of` is used by `ready.rs`; `partition` and `ready_to_release` filter the same Tickets twice.
- `release_state.versions[].notes`: up to 20 KB each for 20 versions in one jsonb.
- `tests/releases_support` builds on `readiness_support` and `writer_support`: one shared rig after integration.

## Needs

| Change | File |
|---|---|
| `.register("advance-releases", ..)` calling `Releaser::new(&state, writer).advance_running()` | `jobs/handlers.rs` |
| New `api/releases.rs` with rows 65-71 over `releases::{releases_page_view, write_notes, edit_note, add_note, remove_note, start_release, answer_release}` (`start_release` gets `state.config.public_url()`), plus `.merge(releases::routes())` | `api/mod.rs` |
| Rows 65-71 in the auth matrix | `tests/auth_matrix.rs` |
| Delete the borrowed `LiveVersion` and `live_version_of`, import `crate::releases::{LiveVersion, live_version_of}` | `views/story_loads.rs`, `views/request_story.rs` |
| `Refresh.release_state: &releases::ReleaseStates(pool)` where `refresh_readiness` is called (`check-readiness`, row 115) | `jobs/handlers.rs`, `api/settings.rs` |
| A process `ForgeWriter` (real `MirrorStore`) reachable from `AppState`, for `Releaser::new` | `state.rs`, `main.rs` |
| One shared `ActionResult`; `releases::ActionResult` then goes | `api/` |
