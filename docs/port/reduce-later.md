# Reduce later, and what was dropped

Two lists from the port. "Reduce later" is code that was ported and can be simplified or deleted. "Dropped" is code of the TypeScript version that was not ported. The headings name the area of the port.

Also dropped with the TypeScript test setup: the check that `DESIGN.md` equals the tokens, the gateway validation job, the intake eval gate before a release candidate, the npm package publish and the docs style test.

## Reduce later

### api-settings

- `verify` probes through `state.forges` (`reader_for`): it has no access to the zero-retry verify

### auth

- Personal API key (`accounts.api_key_hash`, `keys::rotate_api_key`, `revoke_api_key`, `resolve_api_key`, `has_api_key`, routes 86 and 87): fold into agent keys with a scope
- `password::verify` for PBKDF2 (both forms) and `accounts.password_salt`: `SELECT count(*) FROM accounts WHERE password_hash NOT LIKE '$argon2%'` is 0
- Process globals: `limiter::LOGIN_FAILURES`, the proxy warning throttle, the OIDC discovery cache in `oidc/flow.rs`: Move into `AppState` if the integrator wants no globals
- Functions without a route in this slice: `people::{create, update, assert_another_admin, unlock}`, `keys::{mint_agent_key, list_agent_keys, revoke_agent_key}`, `accounts::find_by_forge_login`, `access::{may_open_request, assignment_of, assignments}`: Whatever the settings, requests, webhook and MCP slices do not call

### cli

- `init` opens the browser with `xdg-open`/`open` unless `--yes`; keep or drop with the owner.

### connect

- `Engine::new(&AppState, mirror, outside)`: only tests call it once every engine test builds its engine through `TestApp`.
- `TestApp.merge` (`RecordingMerge`) next to `TestApp::merging`: one of them once the ship tests moved to the forge writer.
- `mirror_support::RecordingNeighbours` and `RecordingEngine`: the pure Mirror tests could run on `LiveNeighbours` with an observing Product.

### core-forge-text

- `text::disclosure::assert_namespaced`, `LabelOutsideNamespace`, `NAMESPACE`: no caller after the dropped call above.
- `readiness::releases_only`, `is_version`: used only by the release module and the readiness check respectively; keep if the releases slice does not need them.
- `readiness::describe_change`: no non-test caller found in the TypeScript.
- `relations::normalised`: used by the relation writer only; `Presence` could be a bool.

### core-intake-requests

- The `flow` entry of `REF_PATTERN` and `PARTS`.
- The intake eval (`modules/intake/eval`) is ported as `intake/eval.rs` (12 cases in `eval_cases.json`, `THRESHOLD`, `evaluate`, the fix-turn accounting); nothing in the TypeScript outside its test drives it.
- `held.ts`, a thin wrapper over `classify`.
- `similar_open` and the mirror search duplicate each other.
- `loadCandidates` and `loadAdoptions` are near-duplicates.
- The `joinExisting` record lookup.
- The role-word tables of requests.

### core-retro-releases

- `findings` (`Axis`, `TicketFacts.findings`, the three `findings*` figures): not shown in the opening, only judged for far-off. Medium confidence.
- `RangeInput::Since` and `RangeInput::LastRelease`: no producer outside tests. Medium.
- `retro::history::NOTE_KINDS`, `INSTRUCTION_FILES`, `FILE_LIMIT`, `NOTE_LIMIT`: constants for the server's SQL and forge calls; no core consumer.
- `insights::figures::median` repeats `median` of `views/insights.ts`; one of the two goes once `views.rs` lands.
- `releases::version::{is_version, is_release}` repeat the semver helpers of `readiness/release-facts.ts`; take the readiness ones once `readiness.rs` lands.
- `Figures` is an array indexed by `FIGURE_KEYS`; a struct with twelve fields would read better if more than `get` is needed.

### core-views-runs

- `runs::steps::plan_progress` is UI-only.
- ACCEPTED event lists are duplicated in `views::stages` (`ACCEPTED_EVENTS`, `ACCEPTING_EVENTS`, `TERMINAL_EVENTS`).
- `timeline.rs` factory helpers (TS) folded into `mark_of`.

### files-knowledge

- `conversations::store::conversation_workspace` and `conversation_record`: only for access checks in the routes; the port review (medium) suggests one loader.
- `comment_file_of` vs `read_file`: near duplicates.
- `attachments::store::check_upload`: only the route pre-flight uses it.

### forge-fake

- `FakeOptions::body_convention` (TS `native: false`) is kept because the task asked for both modes, and there is no `apps/` caller. Only the contract tests and `reopen` need it.
- `PullRequest` times: a PR comment does not touch the PR (as TS).

### forge-github

- `WireIssue` doubles as the blocker wire (`repository_url`), one struct instead of two.
- `Auth::pat` and `Auth::app` hold the credential in the driver; the server rebuilds the driver when a connection changes, nothing is refreshed in place.

### forge-gitlab

- `required_checks` is a stub that answers `[]` without a call (medium).
- Fixtures `diffs.json` and `merge_train.json` are not copied: their readers are dropped.

### forge-kit

- `Answer` carries `link` only; the stored `content-type` of the ETag entry has no reader and is not kept.
- GitHub paginate followed any `Link`; the kit now refuses another origin for both forges.

### forge-read

- `is_git_outage` (the `GIT_OUTAGE` text rule) lives in `limits.rs` for the runner and the server to share; if the runner keeps its own text rule, delete one.
- `Connector::git_token` takes no `Limits` (TS `gitToken(connection, limits)`): the runner's timeout on the installation token call is not carried over.

### gateway

- Price model list and the `changed` price diffs (low).
- Ambient, IAM and Entra presets: product decision pending.
- `cost-outside:<ws>` state stays in USD JSON; the rest of the cost path is micro-USD.

### import

- `checks.sql` repeats the word lists, the number ranges, the `>= 0` rules, the two Memory `CHECK`s and the unique keys of `0001_init.sql` that the old schema does not enforce, so that a row outside is named with table, id and value before anything is written. Without it the same row still stops the import, named by the Postgres error.
- The whole module, once production is imported.

### intake

- `held_items` is a filter over `classified_*`; the board could take the held list from its own `classified_in` call.
- `load_adoptions` and the candidate load repeat the same joins.

### kernel

- Retired production events (`production.approved`, `production.held`, ask reason `production`): still parse and are skipped by the fold. Drop from the enum once the import strips them.
- `Actor::Reporter`: no producer in the kernel.
- `RETRY_BRIEF`: a named constant used by one table row.
- `PatchBy.run_id`: never read by the guard.
- `feature` read as `change` in the record type: drop once the import normalises stored records.
- `record/diff.rs`: used by the UI only; it is suggested to moving it to the SPA.
- `is_early_blocked` is public only for its test.
- The fold clones the state once per event (the reducers take `&State` and build a new one, as in TypeScript). Fine for logs of a few hundred events; take the state by value if it ever shows up.
- `decisions::table` builds the entries of one ask on every call (boxed closures). A static table of data would do.
- `Config.deploy_names`, `Config.deploy_wait_minutes`: not read by the kernel, carried for the mirror and the engine.

### mirror

- `Neighbours`, `Engine`: Seams for slices that did not exist yet. Once relations, readiness, intake and the engine are in the tree, direct calls may do; keep a trait only where a test needs the fake
- `mirror_items.merge_check` (`"<head>@<base>"`) with `conflict_sha`: An encoding of "mergeability known for this head and base"; two nullable columns say it plainly
- `mirror_items` columns `assignees`, `author_trusted`, `author_is_bot`, `closes`, `url`: Written here, read by other slices only; check the readers before dropping
- `ItemHit.rank`: Read as `real` and widened through its shortest decimal text to match the JSON the TypeScript returned
- `hooks::store::Webhook.kind`: A `String`; `ForgeKind` once the Connection row has a typed kind
- `map::lookback_from`: One subtraction

### readiness-releases

- `tickets.rs` keeps `readiness-tickets:<product>`, `suggest.rs` `risk-suggestions:<source>` and `last_check.rs` `readiness-check:<source>` in `instance_state`.
- Seven near-identical SELECTs on `product_releases` in `run_store.rs`.
- `ReleaseReady.tags`, `.sha`, `.since`, `.merged` overlap with `.tickets`.
- `get_repository` on every deploy tick only for the pipelines link.
- `view::source_of` is used by `ready.rs`; `partition` and `ready_to_release` filter the same Tickets twice.
- `release_state.versions[].notes`: up to 20 KB each for 20 versions in one jsonb.
- `tests/releases_support` builds on `readiness_support` and `writer_support`: one shared rig after integration.

### refine-steer

- `turn::core_events` repeats the `StoredEvent` conversion `views/ticket.rs` does inline.
- `prepare` reads the events once more than the view does; it could take them from the caller.
- `steer::context_of` is public only for its snapshot test.

### requests-alerts

- `files_of` vs `load_comment_files` duplicate the attachment read.
- `join_existing` record lookup by `source_number`.

### retro

- `store::memory::{DocumentScope, MemoryError}` and `bauherr_core::retro::memory::DocumentScope` are two enums for one thing; `retro::MemoryError` is a third spelling of the error.
- `ActionResult` is declared here (not exported to TypeScript); the API layer should have one for all areas.
- `RetroRow` repeats `store::Retro` with strings for dates; the SPA type is `Retro`.
- `opening::range_preview` and `build_opening` both load the tickets and their run counts; the start page could reuse the preview.

### run-tools

- `IDLE_PAUSE_MINUTES`: Only the instructions name it and the sentence is a literal; delete with the test in `tests/mcp.rs`
- `decide` among the run tools and `Caller::Person`: When the personal API key folds into agent keys (see `auth.md`)
- `ClientSessionMissing` in `connect`: `clientSession` is optional in the schema and refused afterwards: When the schema may change: make it required
- `AgentsFile.cut` in the frozen context: Never read: the pack reads the text and its flag anew. Drop it when `stage_runs.context` may change shape
- `ClaimInput.executor` as `Option`: Not this slice; `next_work` always passes `Some(Executor::Session)`

### runner-server

- `Neighbours` goes when `runs/tools.rs` and the request comments exist: call them directly.
- `Parts.connector`: `AppState` shows only `dyn Forges`; with the `Connector` in the state the field goes.
- `pull_on` (the pull request already open on the run's branch) is only needed because the Runner sends `sealed` with both submits; it goes if the Runner keeps the number.
- `work.rs` reads record, lifecycle config and events to fold the state; `submit.rs` `pull_of` reads them again. One read when the engine offers the folded state of a record.

### runner

- `ProxyConfig.product` and `ticket` (headers `x-bauherr-product`, `x-bauherr-ticket`): the gateway template reads them, nothing sets them. Wire or drop (medium).
- `Work.read_only` for the `done` stage: legacy of the removed Learn step, the server decides (medium).

### settings

- `repositories` next to `ticket_sources`: Same `full_name` twice; a repository without a ticket source is only a note
- `products.deploy_checks` next to `required_checks`: Two lists of check names
- `connections::{web_origin, forge_config, connection_input, credential_name}`: `modules.md` puts `lib/connection.ts` in `forge_io::reader`; moved here because the form rules need them

### ship

- The Runner's agent and proof commands (`sh -c`) find no node, bun or cargo in the image; the TypeScript image had node and bun. Owner decision: add them or keep the image small.
- `runner-root` compiles the runner tests in a container with its own target cache.

### spine

- `draft_release`, `publish_release`, `start_deploy`: pass-throughs plus the observing check.
- `post_question` is `comment_on_issue` with events; `comment_on_ticket` differs by its marker only.
- `WriteError::Connect(ApiError)`: only because `Forges::forge` answers `ApiError`.
- `already_deferred` (`effects.rs`) repeats in Rust the rule the SQL of `deferred.rs` has (`NOT EXISTS` on a later sent event).
- `write_status` reads the events again although its callers have them.
- `Engine::send_held`: `send_deferred` per Product with a lifted hold; one schedule calls it.
- `pack::{retro_skill, request_skill}`: one caller each outside the slice.

### store

- `ClaimInput.executor` is optional (`None` takes any Product): only tests pass `None` (medium).
- `claim` passes over a record at stage `done`: left from the removed Learn step (medium).
- `PatchInput.writes` and `FieldNotWritable`: with the typed `RecordPatch` the list only catches a caller that sets a field it did not declare (medium).
- `hash_of` is public for the tests and the MCP tools only (low).
- `release`, `release_live`, `finish_run`: three near-identical status updates (low).
- `Run.steps`, `Run.context`, `Run.criteria_checks` are raw JSON, and `RunStatus`, `RunError`, `MAX_STEPS` live in the server, until `bauherr_core::runs` has the types of `core/run/{schema,steps,errors}.ts`.
- `DocumentScope`, `DocumentReason`, `MemoryError`, `DOCUMENT_MAX_LINES` live in `store/memory.rs` until `bauherr_core::retro` has `core/memory.ts`.
- `store::words!` repeats the crate-private `words!` of `bauherr-core`: export that one and drop the copy.

### views-base

- `views/sql.rs` repeats the event lists as SQL literals (a test pins them to the core constants); a bound `unnest($types)` array would remove the copy but then fragments could not be `concat!`ed (medium).
- `RowFilter.history` is a two-value enum used by `requests.ts` and `chunks.test` only (medium).
- `TicketRow.no_session` is a `(Role, DateTime)` pair next to the DTO `NoSession` (low).
- `done_record_ids` is public for the pages slice only (low).

### views-board

- `holds::no_agent_connected` has no caller outside `holds` (kept public for the factory page TypeScript parity).
- Cursor edge: a parked ticket is never part of a lane cursor; a lane page continues over unparked rows only.

### views-pages

- `RequestCursor.changed_at` is a string checked for a trailing `Z`; the TS did the same by regex.
- `GatewayStatus` and `Prices` of `/settings/health` and `/settings/models` are assembled in the handler; they could move to a view.

### views-ticket

- `RunView` and `RunRow` carry `context` parsing by hand because core's `StoredContext` has no `Deserialize`; give it one and delete `context_of`.
- `ticket.rs` clones events once for `failures_of`; build the `AppEvent` vector once.
- `borrowed.rs` `similar_items` splits words with `char::is_alphabetic`/`is_numeric` instead of `\p{L}\p{N}`; identical for the data seen.

### wiring

- `jobs/cost.rs` and the trait `gateway::cost_store::Attribution`: `gateway::cost_store` and `bauherr_core::runs::cost` define the same five types; let the gateway use the core types and call `attribute` directly
- `api::shell::SidebarSource`, `EmptySidebar`: One implementation once the views exist; call it directly
- `api::shell::{NoAgentHold, StageQueue}`: Belong to the holds view
- `sweep_sessions` in `jobs/handlers.rs`: Belongs to `auth::sessions`
- `jobs::Outcome` boxes any error: A handler error is only logged and stored as text

### seed

- `bauherr seed bulk` on its own: only `seed e2e` calls it.

### types

- Hand-written in the SPA: `AnswerRequest`, `PinRequest`, `RetryRequest` and the query types `LaneQuery`, `RequestsMoreQuery`, `CandidateQuery` in `web/src/api/types/requests.ts`; `ApiErrorBody` and `RepositoryNames` (no Rust struct).
- zod validators remain in `web/src/core` (record, retro, notes, run steps, last check) and in the request and conversation clients; only the conversation ones are tied to the generated types. Whether the browser runs the `core` ones was not checked.
- Several generated files in `web/src/api/generated` have no importer (request bodies, query strings, engine state and parts of views). The derives stay; delete a derive only with the route that needs none.

### wire2

- `runs::tools::Deps.engine` is always `&state.engine`; the field can go.
- `AppState.forges` and `.connector` are one object behind two types.

## Dropped

### api-settings

- `only(user)` of every action, `revalidatePath`: The `Admin` extractor answers 404; the SPA revalidates after `saved`
- `NEXT_REDIRECT` rethrow in `run`: `FormState.redirect`
- `deleteSourceMirror`, `deleteProductMirror` before `removeDoc`: Foreign keys cascade (settings notes)
- Re-check of the creating account in `createWorkspace` (`withLoginLock`, tenants append): `workspaces::create` adds the membership in its transaction

### auth

- `login-lock.ts` queue per email (`withLoginLock`, `MAX_LOGIN_WAITERS`, `LoginBusy` for a full queue): Existed because Payload rewrote the `sessions` array of the account; a session is a row now. 429 stays for the IP limit only
- `oidc-session.ts` signed session token (`signSession`, `verifySession`, `typ`/`aud`/`v`), `sessionVersion`, the Payload `AuthStrategy`, cookie `payload-token`: Sessions are opaque tokens in `sessions`; "bump the version" is `DELETE FROM sessions WHERE account_id`
- Payload REST `/api/bauherren/login`, `logout`, `me`; the API-key header `bauherren API-Key <key>`: the personal key is a bearer on `/mcp` only
- `replaceAgentKey`, `inLiveWorkspace`: Only their definitions exist
- `resolveAgentKey` throwing `This account is locked.`: Its one caller turned it into the same 401; `resolve_agent_key` answers `None`
- `A signed-in Bauherr is required.` in `rotateApiKey` / `revokeApiKey`: The `Bauherr` extractor is in front
- Field access of the `bauherren` collection (a Product owner may change only own harmless fields): No generic REST any more; the route table decides
- Random 32-byte password of an account created by OIDC: `password_hash` is `NULL`: such an account has no password to guess
- Tests of the above: session token cases in `oidc.test.ts`, parallel sign-ins and pool deadlocks in `login-rest.test.ts` / `login-sessions.test.ts`, `refuses a missing Bauherr` in `api-key.test.ts`: They test dropped code

### cli

- `seed` subcommand of the npm CLI (docker-run of `bun run seed`): owned by the seed slice (`bauherr seed`).
- `--version` flag text of the npm package: clap's own `--version`.
- Windows `cmd /c start` browser opening: the installer is Unix only (env file mode 600 uses unix permissions).

### connect

- `state::MergeNotWired`, `api::shell::EmptySidebar`, `api::shell::StageQueue` (the same shape as `views::holds::StageQueued`): placeholders the wiring left for this slice.
- `readBounded` of the hook route: `DefaultBodyLimit` of axum reads at most `MAX_BODY_BYTES` and answers 413.

### core-forge-text

- `APPROVED_PLAN`, `closeReasonLabel`, `stageOf` of `packages/adapters/src/stage.ts`: they are dead with high confidence (no caller outside the adapters); the forge slices keep what they need. `setStage` is IO and belongs to the forge crate.
- `conflict-note.ts`: already in the kernel as `fold::conflict_note`; `text::status` re-exports it.
- The SQL halves of `relations/{blockers,parts,proposal}.ts` and `readiness/{load,view,...}.ts` belong to the server modules; only their pure decisions are here (`blocker_of`, `state_of`, `part_finished`, `parts_unfinished`, `refused_relations`).
- `readiness/release-facts.ts` `workflowOf` and the other YAML reading: needs a YAML parser and the forge reader, so it belongs with the server `readiness` module (`serde_yaml_ng` is in the workspace). Only the semver helpers and `version_input_of` are pure and are here.
- `readiness/suggest.ts` `suggestRiskAreas`: server module; `RiskSuggestion` is defined here.

### core-intake-requests

- The author branch of `issueCommentBody` and `ROLE_WORDS`: the only caller passes null.
- `mirrorRefined` (server wrapper, not pure), the `RequestModel` alias.
- `fileToken` and `pictureToken` duplicates: HMAC signing stays with the server; `body_of` takes a `link` closure.
- The duplicate `NewComment` and `IntakeFacts` types.
- `NO_REFINEMENT`: replaced by `RefinementView::default()`.

### core-retro-releases

- Nothing of this slice is dead with high confidence.

### core-views-runs

- `classified.ts` (7-line forwarder), payload job glue.

### files-knowledge

- `attachments/body.ts` (`readCapped`): the same loop twice; axum `DefaultBodyLimit` / `Limited` in the route replaces it.
- `repoOf` (`lib/knowledge.ts`): no caller.
- `ImageType`, `AttachmentType` string-union exports and `ATTACHMENT_TYPES`/`ATTACHMENT_KINDS` lists: replaced by the two enums in `attachments/image.rs`. The size constants stay in `bauherr_core::limits`.
- `sameHash` of `attachments/store.ts` (one of three constant-time compares): `constant_time_eq`.

### forge-fake

- `FakeBackend`: `failNext`/`maybeFail`, `setBehind`, `setPullRequest`, `setRerunChecks`/`reruns`, `reviews`, `setAncestors`/`isAncestor`, `setCommits`/`listCommits`, `setQueueSupport`/`advanceQueue` and the whole merge queue, `nextNumber`, `login` setter.
- Label events (`labelEvents`), `claim`/`release`/`unassign`, `addLink`/`frontier`/`listSubTickets`, review threads, `putFile`, `compare`, `listPullRequestFiles`, `resetBranch`, `deleteBranch`, `findRelease`/`latestRelease`/`createRelease`/`updateRelease`, release `contains`. Label changes still consume one clock tick per label, so timestamps match TS.

### forge-github

- `mergePullRequest` options `deleteBranch`, the retarget of stacked pull requests, the branch delete and `branchDeleteError`: `writer.ts:105` never passes `deleteBranch`, and `ForgeWrite::merge_pull_request` returns the sha only. The merge is one `PUT`, no `GET` before it. If the owner wants branch cleanup, `retarget_pull_request` exists on the trait for the caller.
- Everything the forge design dropped (merge queue, review threads, `putFile`, `compare`, `rerunFailed`, webhooks, `claim`/`release`, `frontier`, `labelEvents`, `findRelease`, `createRelease`, `listCommits`, ...).

### forge-gitlab

- Not ported, (no caller in `apps/`): merge trains (`queueSupport`, `enqueue`, `isQueued`, `dequeue`), `listBranches`, public `createBranch`/`resetBranch`/`deleteBranch`/`isAncestor`/`compare`/`closePullRequest` (the last four stay private for `merge_into_branch`), `listPullRequests`, `listMergedPullRequests`, review threads, `listPullRequestFiles`, `rerunFailed`, `putFile`, `findRelease`, `createRelease`, `updateRelease`, `latestRelease`, `listCommits`, `linkLabel`, ticket `claim`/`release`/`unassign`/`labelEvents`/`update`/`addLink`/`listSubTickets`/`frontier`, `mergePullRequest` branch deletion with stacked retargeting and `branchDeleteError`, the fork head-repo lookup (`pathOf`), `Release.prerelease`, the inline-comment half of `reviewPullRequest`.

### gateway

- `completeCheap`.
- `ensureManaged` `tracing` argument and `applyTracing`.
- `gatewayPublicUrl` (replaced by `GatewayConfig::public_url`).
- The re-export hub in the TS gateway module.

### kernel

- `QUESTION_REASONS`, `QuestionReason` (decisions.ts): no use outside the file.
- The re-exports of `fold` and the state types through `lifecycle.ts` and `fold.ts`: callers import `fold`, `state`, `lifecycle` directly.
- `DeployCheck`, `DeployWait` types of deploy.ts: left to the mirror slice; the kernel keeps the pure rules (`names_of`, `starts_deploy_wait`, `commit_checks_url`, `deploy_overdue`).

### mirror

- `deleteSourceMirror`, `deleteProductMirror`: Foreign keys cascade (test `deleting_a_source_removes_its_mirror_and_no_row_of_another`)
- `mirror/collections.ts`: Payload collection configs; the schema is the migration
- `row-values.ts`, the zod row schemas: sqlx binds and `FromRow`
- `match.ts` fragment builders (`anyWord`, `contentWords`, `sharedWords`, `sharesEnough`): Only `search.ts` used them; the SQL is one static statement now
- `HOOK_QUEUE` (`poll`): `jobs` has no queues
- `withTickets`, the `reader.tickets(repo)` half of the reader: `ForgeRead` is one trait since the forge-read slice

### readiness-releases

- `advanceReleasesTask` (`job.ts`): the Payload task wrapper; `Releaser::advance_running` is what the handler calls.
- `createReleaser` and its dependency bag: `Releaser::new`.

### refine-steer

- `core/refine/mirror.ts` as a file: `mirror_refined` lives with the actions.
- The fake models of `app/(app)/lib/fake-{refine,steer}-model.ts` (e2e only): they belong with `seed`/the e2e wiring.
- `RetroModel` closures: `state::Llm` with `Tier::Standard` (the gateway model of the TypeScript was the `standard` tier too).

### requests-alerts

- Similar-request override dependency from `takeTurn` (test hook only).
- Role-word / author branch (already dropped in core).

### retro

- `ConverseDeps`, `ApplyDeps`, `RetroModel`, `retro-wiring.ts` (`held`, `converseDeps`, `applyDeps`): the model is `state.llm` at `Tier::Standard` (the TypeScript asked the `standard` model of the Workspace), the skill is read from `config.pack_dir`, the factory repository is `config.factory_repo`, the writer is a parameter.
- `retro-model.ts` `gatewayModel` and `fake-retro-model.ts`: the gateway is `GatewayLlm`; the scripted twin of the fake model is in `tests/retro_support`.
- Nothing of this slice is dead with high confidence.

### run-tools

- `Contexts`, `Access` exports of `tools.ts`, the zod row schemas of the pack queries: Only their definitions exist; rows are `FromRow` structs
- The SDK server object per request (`McpServer`, `registerTool`, transport): `mcp.rs` answers directly

### runner-server

- `deps.ts` `RunnerDeps` indirection (`beatMs`, `agent`, `access`, `engine()`): the parts are fields of `RunnerServer`.
- `index.ts` job glue (`runner.tick` job, `runOnce`): the pool of `bauherr_runner` asks the queue itself.
- `markRefused` from the Runner path: the engine's `submit` counts the attempt (runner notes, deviation 3).

### runner

- `StepRecord`, `ToolCallRecord`, `AgentState.toolCalls/steps/results`, the PostToolUse recording, `types.ts`.
- `mergeBase` of `clone.ts` (only tests and README used it).
- `ExecuteOptions.instructions` (always empty), the `RunnerDeps.beatMs/agent/model/access` indirection (now `RunnerConfig` and `Work`), `runOnce` job glue (`run_once` claims directly), `maxRuns` parsing (server config).

### settings

- Admin-only field and provider access checks of Payload collections: REST CRUD is gone; every settings write sits behind the Admin extractor
- `assertProviderAllowed`: Replaced by the schema CHECKs on `connections`
- `PURGE_ORDER`, `PURGE_CASCADED`: Foreign keys cascade; `human_touches` is `SET NULL` (test `every_table_of_a_workspace_goes_with_it`)
- `dropProductFromAssignments`, `unlinkPeople`, `deleteSourceMirror`, `deleteProductMirror`: Foreign keys cascade
- Mirrored provider columns of `connections`: Dropped from the schema
- `lockAccount` hook: Handled in `auth::people`

### ship

- CI: `gateway-validate`, `design:check` (DESIGN.md equals tokens.json), the `cli` job (npm pack), `cli-smoke` through npx (replaced by `smoke`), the `eval-intake` gate of cut-rc, the npm publish job of release, `e2e-isolation.sh` (no workflow called it). The `e2e` jobs no longer drive the production image (it has no `seed` subcommand): both run a test build with `--features fake-forge`.

### spine

- `openBlockers`, `isBlocked` (`relations/store.ts`): no caller outside tests.
- The `types` parameter of the relation functions and the "relation type added to the list (c6)" tests: the set is closed (three keys, database CHECK).
- `relations/forge-ops.ts`: one caller, inlined into `forge_link.rs`.
- `openIssues`, `SeriesIssue`, `linkSeries` (`forge/writer.ts`, `forge/relation-writes.ts`): no caller outside the writer and its test. The spec (forge-mirror 9.19) keeps them only if #624 is ported, and DECISIONS builds nothing of #624.
- `addRelation`, `removeRelation` of `relations/relate.ts` (store only, no forge): called by tests only; the UI and `keep.ts` use the writer's.
- The `error.name` fallback for an empty message in `keep.ts`: every refusal carries a sentence.
- The zod row schemas of `write-store.ts`: `FromRow` structs.
- `jobs/engine-deps.ts` as a builder: `Engine::new(&AppState, mirror, outside)` is the whole wiring; the injectable `config` and `modules` of `AdvanceDeps` had one value each.
- `storeAnswers` as a function: one caller; the mapping is the core's `with_answers`, the patch is in `decide.rs`.
- `closedByAdoptedPull` as a function: one caller, a Mirror lookup inlined into `archive.rs`.

### store

- `hasQueuedRun`, `runAgentTask`, `workNext` of `jobs/runner/index.ts`: glue of the Payload job queue. `bauherr_runner::run_once` claims directly.
- `rowSchema`, `eventRowSchema`, `idRowSchema`, `runRowSchema`: zod coercion of driver rows; `FromRow` reads typed columns.

### views-base

- `classified.ts` is not ported here; see Borrowed.
- `sql.ts` constants `STAGE_ENTRY`, `TERMINAL_EVENTS`, `DAY_MS`, `AGENT_SILENCE_MS`, `list`, `ENTRY_TABLE` as values: they live in `bauherr_core::views::stages` and as literal fragments in `sql.rs`.
- `rowSchema`, `edgeRow`, `refRow` and the other zod row parsers: `FromRow`.
- `Fragment`, `queryRows`: replaced by `bind_filter`.

### views-board

- `views/classified.ts` forwarder, and the `heldItems` helper (covered by `held_of`).

### views-pages

- TS `mayOpenRequest`: replaced by `auth::access::may_open_request`.
- TS `forgeCheckNames` of product settings: `settings::products::forge_check_names` exists.
- TS `sentenceOf` export.

### wiring

- `reclaimStaleJobs`, `STALE_JOB_MS` as a reclaim age, `syncJobEnums`, `scripts/reclaim-orphans.ts`, the `run-agent` task: Payload queue glue. The schedule name `reclaim-jobs` stays and cleans the new tables
- Startup grace of `staleTasks` (a task without rows is stale once a sibling with the same cron completed twice): A schedule gets its row at its first start, so "no row" only means "not started yet"
- `.next/BUILD_ID` time in `appVersion`: Next build marker
- `scripts/jobs-runs.ts`: `work` in `main.rs`; the Runner pool comes with the `Server` implementation
