# Defects

Known defects. The part below "Ported as they were" behaves like the TypeScript version on purpose; each entry says where, what and a suggested fix. The headings name the area of the port that found it.

## Open on the Rust branch

Gaps of the port itself, as seen when this page was written. Remove an entry when it is closed.

- A first Admin comes only from `bauherr seed`, which also creates the `getbauherr` Workspace and needs `ANTHROPIC_API_KEY`, `BAUHERR_ADMIN_PASSWORD`, `BAUHERR_ADMIN_EMAIL` and `GITHUB_TOKEN`; there is no first-run page. Fix: a first-Admin command without the Workspace.
- `GATEWAY_UI_URL` is read but nothing links to it.
- The intake eval has no runner outside its test (`crates/core/tests/intake/eval.rs`), so `cut-rc.yml` has no intake quality gate.
- No CI step validates the gateway configuration against the real gateway binary.
- Only `ci.yml` and `site.yml` have run on GitHub; the release, promotion and deploy workflows of the Rust stack have not.
- `rust-toolchain.toml` follows `stable`: a new Rust release can fail CI on a new clippy lint (the first run did, 1.101 in CI against 1.99 locally and in the image). Fix: pin the version and raise it on purpose.
- `crates/server/tests/auth_matrix.rs` does not fail on a route it does not list: each new route adds its row by hand.
- `tests/wiring.rs` `serve_warns_when_the_sign_in_limit_per_address_is_off` failed once in a 31-file run and passed alone.

## Ported as they were, or found while porting

### api-settings

- `workspace.rs#rotate_key` (TS `rotateKey`): The new gateway key is stored before the gateway is asked; with the gateway off or failing the Workspace keeps a key the gateway does not know and the page says "gateway management is off". Fix: Call the gateway first, or store in one transaction with the call
- `connections.rs#verify` (TS `verifyConnection`): An LLM Connection "verify" is a re-publish (`llm::republish`), the TS no-op `update` that fired Payload hooks; the button shows `saved` even when the key was refused (the outcome is recorded on the Connection only). Fix: Return the recorded `lastError` as the sentence
- `people.rs#save_bauherr` (TS `githubKnows`): A login is checked against the first GitHub Connection of the current Workspace only, and an unreachable forge counts as "known". Fix: Check every GitHub Connection, tell the person when the check could not run
- `FormError::account` (TS `accountError('id', ...)`): A stale account write answers on the field `id`, which no form shows. Fix: Show it as `error`

### api-releases-product

- Releases page (TS `releases/page.tsx`): a `product` of another Workspace silently shows the first Product of this one (writes answer 404). Fix: answer 404.
- `POST` readiness ticket (TS `makeReadinessTicket`): a Product of another Workspace answers `This gap is gone or cannot become a ticket: reload the page.`, not `Not in this Workspace`. Fix: check the Product first.

### api-tickets

- Relation removal (TS `relation-actions.ts`): the other ticket is not checked against the Workspace. With group `blocked-by` or `part-of` the keeper can be a record of another Workspace, and the writer asks that forge to remove a link of two issues of one repository. Fix: refuse when either item is outside the Workspace.

### auth

- `auth/oidc/account.rs#workspace_ids` (TS `auth/oidc/callback/account.ts#tenantsFor`): The Workspace claim is matched by slug without looking at `archived_at`: a sign-in writes a membership of a deleted Workspace. Fix: Add `AND archived_at IS NULL`
- `auth/oidc/mod.rs#redirect_uri` (TS `lib/oidc.ts#redirectUri`): `PUBLIC_URL` with a slash at the end gives `//auth/oidc/callback`. Fix: Trim the slash, as `Config::public_origin` does
- `auth/limiter.rs` (TS `lib/login-lock.ts`): The per-IP count lives in the memory of one process: two servers count apart, a restart forgets. Fix: A table, or keep it and say "one server" in the docs
- `auth/limiter.rs#client_ip`: Every request with fewer `x-forwarded-for` entries than `TRUSTED_PROXY_HOPS` shares the key `ip:unverified`: behind a wrong proxy setting, 10 failures of anyone block password sign-in for all for a minute. Fix: Fail the start when the first request shows the mismatch, or key on the socket address
- `auth/login.rs#check` (Payload `login` operation): An unknown email is refused without hashing anything: the response time tells whether an account exists. Fix: Verify against a fixed dummy hash when no account is found

### cli

- `lint_pack` (port of `lint.ts`): an empty glossary file counts as missing (`!context` in the TypeScript); ported as is. Suggested fix: test for absence only.

### connect

- `mirror/sync.rs#refresh_item` (TS `refreshItem`): A delivery for a pull request stores it without asking whether it still merges: a conflict is seen by the next `sync-mirror`, up to a minute later. Fix: Check mergeability in the refresh of a pull request of a Ticket in Verify or Ship
- `mirror/live.rs#after_stored` (TS `afterSync`): A failure of the reactions of one Ticket ends the pass for the Tickets after it. Fix: React per Ticket and collect the failures
- Seen while testing, not checked against every TypeScript path: when a blocker without a Ticket is closed on the forge, nothing advances the Ticket it blocked (`blocked_by_record` starts from a Ticket, `records_of_items` finds only the Ticket of the issue itself). In `core/engine.ts` and `core/relations/blockers.ts` no other caller was found.

### core-forge-text

- `parsePathSets` (`lib/path-sets.ts`): `name in out` runs on a plain object, so the set name `constructor` is refused as "listed twice". Fix: `Object.hasOwn(out, name)`.

### core-intake-requests

- `asFactoryIssue` makes the candidate trusted and not a bot, which also sets `external` to false.
- `partOf` (refine refs) decides a criterion by `startsWith('c')`, so any ref starting with `c` counts as one.
- The refine prompt says "at most 7 criteria / 7 plan steps" but `applyBriefPatch` does not enforce totals.
- `sendRequest` writes to the forge inside the database transaction; recovery relies on `reference`.
- The third-round branch of `acceptRound` is reachable only by a direct call: `checked` refuses a reply with questions once `rounds >= MAX_ROUNDS` before `acceptRound` runs.
- `displayRef` with a non-numeric `original` goes through `Number(original)` and yields NaN.

### core-retro-releases

- `build_outcome`: a change the owner already has in the outcome replaces the whole fresh change of a later proposal revision with the same id (title, section, remove and add too), not only its decision and edited text.
- `limit_notes`: tickets of the other kind are put on the cut list while an entry is read, also when that entry is then dropped for an empty sentence. They still get their own plain item if no other entry covers them.
- `clean` is not word-aware: `a/b/c#1` becomes `a/` (the reference `b/c#1` is cut out of the middle) and `version#2/3` becomes `version /3`.
- `edit_item` marks an item edited even when the new text equals the old one.
- Two semver orders exist: `insights::range::compare_versions` (pre-releases compared identifier by identifier, build metadata refused) and the order of `readiness/release-facts.ts` (`localeCompare` of the pre-release part, build metadata accepted). Only releases without pre-release part are sorted by the second, so `releases::version` sorts by the three numbers. Suggested fix: one semver module.
- `apply_retro` of an applied Retro returns before any permission check. Suggested fix: check the person first.
- `with_agreed` reports a change when the stored list had a duplicate, as the TypeScript does with `new Set`.

### core-views-runs

- `views/labels.rs`: the TS `ticket.closed` label is "undefined" for reasons the event parser does not admit. Rust falls back to "The ticket was closed" (unreachable in practice).

### files-knowledge

- `checked_file` (`conversations/files.rs`): a declared `image/*` type is not compared with the bytes; any picture bytes pass and the sniffed type is stored (declared `image/png` with JPEG bytes is stored as `image/jpeg`; declared `image/gif` with PNG bytes is accepted). They are meant to match. Fix: compare `sniffed == declared` for pictures.
- `receive_upload`: `IMAGE_MAX_BYTES` (2 MiB) is not checked in the store; only the HTML cap is. The route enforces the picture cap while reading the body (`DefaultBodyLimit`), so a caller of the store alone can store any picture size.
- `request_upload` counts and inserts without a lock: two parallel requests can pass the limits together. `receive_upload` re-checks under the record lock, so stored images stay within the limits.

### forge-fake

- None found in the TypeScript fake that needed porting as a defect. The fake's `merge` ignores the stacked-PR retarget and branch delete of TS `mergePullRequest` on purpose.

### forge-github

- `github-pulls.ts` `listChecks`: commit statuses are read from one page (`per_page=100`); a commit with more statuses loses the rest. Suggested fix: paginate `statuses`.
- `github-releases.ts` `releaseOf`: every listed release costs one `/commits/{tag}` call (up to 30 on `list_releases`). Suggested fix: resolve the tag only for the releases the caller needs.
- `github-forge-base.ts` `graphql`: `/graphql` is appended to the API root; a GitHub Enterprise Server root `…/api/v3` yields `…/api/v3/graphql`, which that server does not serve (it expects `…/api/graphql`). Only `mark_pull_request_ready` uses it. Suggested fix: derive the GraphQL url from the root.
- `github-tickets.ts` `get`: a `Blocked by:` entry of the relations block that is not a number is dropped, because blockers are `i64` here (TS kept the string).

### forge-gitlab

- `gitlab/releases.rs` (TS `gitlab-releases.ts`): GitLab has no draft. `list_releases` and `release_by_tag` return upcoming releases (the emulated drafts) as published, with `draft: false`; so does `draft_release` for a tag that already has a release. Only the release `draft_release` just created has `draft: true`. Suggested fix: `draft = released_at > now` in the mapper and drop upcoming releases from `list_releases`/`release_by_tag`.
- `gitlab/releases.rs`: `list_releases` reads only the 30 newest releases, no paging.
- `gitlab/merge.rs`: `merge_into_branch` leaves the temporary MR and branch behind when GitLab accepted the merge but has not finished it; the next call deletes the branch first.
- `gitlab/merge.rs`: the train refusal text (about 330 characters) is cut to 300 by `ForgeError::from_status`, so its last clause ("the train branch must accept merges from the bot.") never shows. Same in TS (`GitlabError` slices to 300).
- `gitlab/repo.rs`: `is_ancestor` answers `NotFound` for an unknown base commit instead of false; `merge_into_branch` with an unknown head sha therefore fails with `NotFound`.
- `gitlab/issues.rs`: `add_sub_issue` refuses even when the child already has this very parent.
- `gitlab/mod.rs`: the member (trust) cache never expires for the life of the client.
- `gitlab/issues.rs`: `list_issue_comments` drops a note whose `updated_at` is missing or unreadable when `since` is given (TS `Date.parse('')` is NaN).

### forge-kit

- `probe.rs` (TS `release-probe.ts`): the SSRF guard is a hostname regex only; a DNS name that resolves to a private address passes. Suggested fix: resolve and refuse private ranges before the request.
- `text.rs` (TS `body-convention.ts`): a line `Parent:` followed by only whitespace is read by the TS regex as the value of one space; ported as "no value". Harmless.

### forge-read

- `core/forge/limits.ts` `hold`: reads the current hold, then writes; two workers can both write. Ported as it is (no lock); a shorter hold can overwrite a longer one written in between. Suggested fix: one `UPDATE ... WHERE paused_until is null or < $new`.
- `core/forge/limits.ts` `connectionOfRecord`: `LIMIT 1` without `ORDER BY` picks any ticket source of a Product with several. Ported with `ORDER BY s.id` (the order `holdOfProduct` already uses).
- `lib/adapters.ts`: `appAuths` never forgets an entry; a rotated App key leaves the old client in the map. Ported (the Rust map is keyed the same way).
- The data model notes list `connections.forge_limits` as never written; `core/forge/limits.ts` writes it by raw SQL. The column stays.

### gateway

- `archiveWorkspace` nulls `gateway_key`; restore does not bring it back. A restored workspace needs `ensure_key` again. Fix: keep the key on archive, or re-ensure on restore.
- `ensureKey` reuses the session key when the file exists. Fix: rotate on workspace delete.
- Price model list order is insertion order in TS; the port sorts alphabetically (BTreeMap). Display only.
- `render_models` sorts by byte order, TS used `localeCompare`. Slug characters are `[a-z0-9-]`, so the order is the same in practice.

### intake

- `core/intake/enter.ts`: `advance` runs after the creating transaction; a crash in between leaves a Ticket nobody advances until `reactToOpenRecords` reaches it. Ported (the sweep order keeps that net).
- `core/intake/timing.ts`: the reminder is posted after its event is recorded and a failed post is dropped; the reporter may never see it. Ported. Suggested fix: record `forge.write.failed` and retry on the next sweep.
- `core/intake/pacing.ts`: the slot count reads outside the record lock; two Briefs started at once can both pass at limit - 1. Ported.
- `core/intake/candidates.ts`: the budget counts `data.source.external` records of the last 24 h by reporter login, so a record entered through the `bauherr:intake` label by another login with the same name shares the count. Ported.

### kernel

- A `discard` on the ask `question:parked` closes the Ticket but issues no forge close or comment: `question:parked` is missing from `DISCARDING`.
- A refused merge is stored as `run.failed` with stage `ship` and the made-up run id `merge`; the fold counts it as a failed run and sets `merge_refused`.

### mirror

- `react_run::react_locked`: Returns early for every closed Ticket except an archived one. A Ticket closed on the forge is never restored when its issue is opened again, although `react::issue_reopened` handles it and `open_records` lists it. Fix: Let `Closed::ClosedOnForge` pass the guard
- `pulls::reconcile`: Any forge error while reading an item again marks it gone: a rate limit or an outage too. Fix: Mark gone only on `ForgeError::NotFound`, pass the rest on
- `react_store::records_of_items`: A changed pull request makes every Ticket of the repository in Verify or Ship react, not only its own; the join does not compare `source_forge`. Fix: Join on `r.pr = i.number` for all Tickets
- `react::reporter_replied`: Compares the forge time of a comment with the server time of the `forge.write.done` event; clock skew can miss a reply or count an older comment. Fix: Compare with the forge time of the question comment in `mirror_comments`
- `store::upsert_item`: The row is unique per `(workspace, repo, number)` and `source_id`, `product_id` are overwritten: two sources of one repository in a Workspace share and fight over the rows. Fix: One ticket source per repository and Workspace in the schema

### readiness-releases

- `load.rs` (TS `load.ts`): Only the first ticket source of a Product (`ORDER BY id LIMIT 1`) is read. Fix: Read all sources, or forbid a second one
- `workflow.rs` (TS `jobRunsOnDefault`): A GitLab rule counts for the default branch when its `if` merely contains the branch name (`$X != "main"` counts). Fix: Parse the condition
- `workflow.rs`: `branches: [release/*]` matches only by literal equality, `*` or `**`. Fix: Use a glob
- `ticket.rs`: Network call under the advisory lock and an open transaction. Fix: Reserve with the `reference`, call outside the lock
- `release_facts.rs`: A staging deployment with an empty `url` counts as an address but the commit endpoint is not probed. Fix: Treat an empty url as none
- `run_store.rs` `claim`: The 2-minute lease is the only guard between workers; a tick longer than that runs a step twice. Fix: Heartbeat, or `FOR UPDATE SKIP LOCKED`
- `run.rs` `advance_running`: The first error ends the tick, later runs wait for the next one; a run whose claim another worker holds still counts as advanced. A running run of a Product that only observes fails every tick, so the runs after it, of any Workspace, do not advance until that Product is switched on or the run is gone. Fix: Collect errors per run; count only claimed runs
- `notes_store.rs` `change`, `write_notes_for`: Notes are read, changed and written back without a lock: two edits at once keep only the later one. Fix: One transaction with `FOR UPDATE` on the notes row
- `run.rs` `create`: The unreleased notes are rewritten before the run is created; a refused create leaves the regenerated notes. Fix: Write notes and run in one transaction
- `steps.rs` `wait`: The 30 minutes count from the `at` of the deploy step; a deploy step that failed and was retried restarts the clock. Fix: Count from the first deploy start
- `run.rs` `answer`: `check-again` keeps `link` and `at` of the failed step; an answer for a run that has not failed, or an unknown option, does nothing and says nothing. Fix: Clear them; answer a refusal
- `run_store.rs` `create_run`: The notes copy is `ON CONFLICT DO NOTHING`: a version row left by an earlier attempt keeps its old notes. Fix: Overwrite
- `view.rs` `source_of`, `run.rs` `place_of`: Only the first ticket source of a Product is released. Fix: As in step 1
- `ready.rs`: The proposal still names a next version (`v0.7.1`) while a run of `v0.7.0` is open. Fix: Propose nothing while a run is open

### refine-steer

- `core/steer/store.ts` `steerConversation`: find then create without a lock; two first messages at once can start two steering conversations (the lookup then takes the lowest id).
- `core/steer/store.ts`: the conversation is found by its title `Ticket <id> steering`; a conversation of the same title on the same record is taken over.
- `core/refine/turn.ts` `prepare`: the record and the mockup are read before the model call without a lock; only `persist` guards with the version, so a concurrent change fails the turn (`Record N changed while the factory thought: try again.`) instead of being merged.
- `lib/mockup-setting.ts`: a Workspace without a model Connection counts as "writes mockups" (`undefined !== '0'`).
- `core/steer/intent.ts`: `own-answer` is offered as an option on an agent question and needs words, so the chat can propose it; nothing says what the words answer.

### requests-alerts

- `requests/send.rs` `send_request`: forge write happens inside the DB transaction holding the advisory lock; holds two pool connections. Fix: open the issue before the transaction, keyed by the reference.
- `alerts/parse.rs`: a severity word like `constructor` resolves through the JS prototype in TypeScript; Rust gives Normal.
- Comment refusals (`check_comment`) would be a 500 in TypeScript; they map to 400 here.

### retro

- `startRetro` (`converse.ts`): the Product is not checked against the Workspace for a date range; a foreign Product id makes a Retro with empty figures. Fix: look the Product up in the Workspace first.
- `rangeOf`: a tag without a release (or a backwards range) is a plain error, a 500 in the action. Rust: `Error::Range` is `Internal`. Fix: answer a `RetroInvalid` sentence.
- `day` of `retro-range.ts`: a date is read like the JavaScript `Date` of Bun reads it, so `2026-02-30` is 2 March and `2026-04-31` is 1 May (day 0 and above 31 are refused). Fix: refuse a day the month does not have.
- `tagsOf` of `retro-start.ts`: the release pattern has no end anchor, so `v1.2.3foo` counts; the sort then throws on it and the whole list is empty (two tags or more). Fix: anchor the pattern.
- `prepareOpening`: two concurrent calls both ask the model; only the first answer is stored. Fix: take the lock before asking.
- `sendMessage`, `acceptProposal`, `prepareOpening` do not look at the state: they work on an applied Retro too.
- `instructionFiles` swallows every error without a log.
- `ticket_titles` of `history.ts`: the ids the model cited as evidence are read without the Workspace, so a foreign ticket's title can show on the conversation page. Fix: `AND r.workspace_id = $2`.
- `sendMessage` unions the reply's agreed ids into the `agreed` loaded before the model call: a proposal accepted meanwhile is lost. Fix: union in SQL.
- `applyRetro`: two concurrent calls both pass the `saved` check and write the kept changes into the Memory document twice (tickets are guarded by the forge reference). Fix: lock the retro row or re-read `saved` before each document.

### run-tools

- `runs/tools/next_work.rs#run` (TS `tools.ts#nextWork`): The claim is committed before the pack is built. Only a missing module gives the run back; any other failure of the pack leaves the run claimed until the lease expires. Fix: Release on every pack error

- `mcp.rs#handle` (TS: the SDK transport): a batch may hold 100 `fetch_file` calls, so a body of a few kilobytes is answered with up to 100 files of 10 MB as base64 in one response held in memory. Fix: one `tools/call` per batch, or cap the answer.

### runner-server

- `work.rs` `without_facts`: only the top-level `properties` and `required` lose `pr`, `headSha`, `patchId`. The Build schema is an `anyOf`, so its branches keep them and the agent still sees fields it must not fill. Fix: strip in every `anyOf` branch.
- `mod.rs` `claim`: a run whose stage has no module is released, queued again by the engine and claimed again at the next look of the pool (every 5 s, forever). Fix: park the ticket in the engine when the module is missing.
- `submit.rs` `store_proofs`: a refused first submit leaves its proof rows; the fix turn inserts them again.
- `submit.rs` `failed`: only a failed git command can put the Connection on hold; an agent turn that died of the same outage fails the run, as in TypeScript. Fix: let the Runner say what kind of failure it was.

### runner

- `work.rs` `keep_alive`: heartbeat errors are swallowed, so an agent whose lease is gone keeps running until the next heartbeat that counts (the seal). Fix: cancel the turn on `LeaseLost`.
- `pool.rs` `Pool::stop` waits for every run in flight (up to 25 minutes per turn). Fix: abort the children and `release` the runs.
- `guards.rs` `egress_guard` is a pattern over the command string: `python -c`, `node -e`, `npm run <script>` pass. Real isolation is the network policy of the worker container. Proof commands share the weakness.
- `proofs.rs`: output past 16 MiB kills the command and reports exit code 124 with "stopped after N seconds", as `maxBuffer` did in TypeScript. Fix: say what happened.
- `seal.rs` holds the lease with a heartbeat, which checks claimed status only; whether a lapsed but unexpired lease counts is up to the server's `heartbeat`.

### seed

- `bauherr seed admin` resets the password of an existing Admin on every run (as the script did).
- `bauherr seed admin` does not clear a sign-in lock.

### settings

- `views.rs#load_products` (TS `ProductRow.sources[].polledAt`): Shows `ticket_sources.updated_at`, not `last_polled_at`. Fix: Select `last_polled_at`
- `archive.rs#purge_due` (TS `purgeDueWorkspaces`): A Workspace that fails to purge is logged and tried again next run, forever. Fix: Count failures, alert
- `workspaces.rs#create` (TS `createWorkspace`): The TS made two non-atomic writes; here the row and `ensure_key` share one transaction, so a gateway error now refuses the create. Fix: Intended; the old half-created Workspace is gone
- `alerts/store.rs#create_alert_secret` does not set `products.updated_at`; the Payload update did.
- `views.rs#load_health`: The job counts are instance-wide, not of the Workspace. Fix: Add `workspace_id` to `jobs`

### spine

- `core/forge/write-session.ts`: a write is event, forge call, event, Mirror write, each its own statement. A crash after the forge call leaves `forge.write.started` without an end and the Mirror stale until the next sync. Ported. Suggested fix: reconcile started-without-end on start.
- `core/forge/merge-pending.ts`, `core/relations/forge-link.ts`: the read-again after a 5xx is tied to `GithubError`; a GitLab 5xx on a merge or a link is passed on unread. Ported (`connections.kind`). Suggested fix: decide per forge error class, not per forge.
- GitLab's own "still merging" answer (`ForgeError::MergePending`) was a plain error in TypeScript, so the Ship run failed where a GitHub pending merge waits. Ported: `Merge` answers it as `MergeError::NotReady`. Suggested fix: answer `Forge(MergePending)` and let it wait.
- `core/relations/keep.ts`: an error that is no refusal (forge 4xx, database) is swallowed; the kept relation is not written and nothing tries it again. A forge answer inside a started write leaves the writer's own `forge.write.failed`; an error before the write starts (database, forge client) leaves no trace. Ported. Suggested fix: return the error for anything that is not a refusal, and write the relation again after a hold.
- `core/relations/proposal.ts`: a proposed ticket that is not mirrored passes the check, and so does everything when the record's own issue is not mirrored; `keep.ts` refuses it only after approval. Ported.
- `core/relations/store.ts` `deleteEdge`, `edgesOfItem`: scoped by item id only, not by Workspace (ids are global). Ported.
- `core/relations/rules.ts` sentence "#1 cannot blocks itself." Ported with the core.
- `core/forge/write-store.ts` `findIssueByReference`: matches the reference at the end of the body by `LIKE`; a body that was edited after the reference is not found and a second issue is filed. Ported.
- `core/deferred.ts`: sending the drafts of a Product that still observes defers every draft again, so each is posted twice once the Product is switched on. Ported (`engine_effects.rs` keeps the observing call in its own test). Suggested fix: skip a Product that observes.
- `core/decide.ts` `passIfSettled`: folds without the Product's fold options and logs `verify.passed` with the run id `dropped-criteria`, which is no run. Ported.
- `core/decide.ts`: the follow-ups of a decision (advance, kept relations, effects, resume parked) are separate steps after the commit; a crash between them leaves the decision without its follow-up, and kept relations are written after the advance that reads the blockers. Ported.
- `core/archive.ts` `restore`: the issue is reopened before `ticket.restored` is logged; a failed append leaves it open on the forge and closed here. Ported.
- `core/submit.ts` `expireRuns`: a crash between the commit and the advance leaves a ticket with `run.expired` and no next step until something else advances it. Ported. Suggested fix: let the sweep also advance records that wait on agents without a live run.
- `core/decide.ts` `keptRelations`/`keepOnly`: every decision that does not approve a Brief answers an empty kept list, and `kept.length !== relations.length` then writes it. A `request-changes`, a `retry` or an `accept` on a record with proposed relations empties them and raises the record version. Ported (`engine_decide.rs` pins it). Suggested fix: write the kept relations only when approving.

### store

- `runs/leases.rs` `enqueue`: when the live run ends between the insert and the read of the live run, the caller gets `RecordNotFound` for a record that exists. Fix: call it under the record lock, or try the insert a second time.
- `runs/leases.rs` `authorize`, `heartbeat`, `release`: the lease time is not checked, so a run past its lease still submits and extends until `expire` ends it. Fix: refuse a token whose `lease_expires_at` is before `now`.
- `runs/leases.rs` `claim`: `model` comes from the agent session only, so a run of the Runner never has its model on the row. Fix: let the Runner pass the model it chose.
- `runs/leases.rs` `claim_for_runner`: `leased_by` is `runner-<role>` for every worker process, so the runs of a dead worker cannot be told apart and wait for the expiry. Fix: name the process (`runner-<host>-<pid>`) and release its runs at start.
- `store/memory.rs` `read_document`, `document_versions`: a Product document is found by the Product id alone; only `save_document` checks that the Product belongs to the Workspace. Fix: add `workspace_id` to the read.

### views-base

- `rows.rs`: `question_drafted` is true when NO question write finished after the last ask. Fix: rename to `question_posted` with the opposite value and flip `status_of`'s use.
- `rows.rs`: `LEFT JOIN stage_runs` on queued/claimed assumes one live run; the new schema enforces it with `stage_runs_one_live_per_record_idx`, so the assumption now holds.
- `time_load.rs`, `refs.rs`, `rows.rs`: the mirror title join has no `kind` condition (TS the same). It is safe only while `mirror_items` is unique per `(workspace_id, repo, number)`, which also means a GitLab issue `#5` and merge request `!5` cannot both be mirrored. Fix: add `kind` to that unique key and to the joins.
- `attachments.rs` `load_mockups`, `load_run_*`: not scoped by Workspace (TS the same); the callers authorize by record or run id first.
- `rows.rs`, `views/status.rs`, `views/time_split.rs`: a non-live row without a terminal event renders `ended: closed` with `closedAs: None`. Fix: derive `ended` from the terminal event only.

### views-board

- `loadInbox`: the group total is 0 when the group size is 0 (kept).
- The inbox chunk always carries a cursor when it has cards; `/api/inbox/more` returns it only for a full page (as the clients filter by fullness).
- `first_look` reads `data.source.external` without a coalesce: a record without the key counts as not ready (kept).

### views-pages

- Forge comment ids in the request story are `comment-{at}-{author}`, not unique when one author comments twice in the same instant. The mirror comment id would be unique.
- The `item_url` lookup joins `mirror_items` by workspace, repo and number with no `kind` condition: an issue and a pull request of one number can swap.
- The live event falls back to the epoch when a release has no `claimed_at`.

### views-ticket

- `ticket.rs`: intake comment `forge_created_at` null reads as the epoch (JS `z.coerce.date(null)`); not fixed.
- `ticket_relations.rs`: a related item reads `Closed` by the mirror state, not by the record's ended state; a closed record behind an open issue still shows its stored stage.
- `borrowed.rs` `similar_items`: ranking is `f32` as in Postgres `ts_rank`; ties order by id, so ranks equal to the display precision can swap with another database version.
- `sessions.rs`: a session that never connected falls back to `created_at` for both timestamps (the TS read null as epoch-less); only the shape of the string differs.

### ticket page (web)

- `web/src/components/assistant-ui/elements/thread.aui.tsx` (`turnAnchor="top"`) with `web/src/components/ticket/TicketConversation.tsx` (`overflow-visible` below 1100 px): at 390 px the document grows while a chat turn runs (about 3 000 px to 67 000 px during a 1.5 s answer) and shrinks back when the turn is over; the same on the old page. Fix: no `turnAnchor` where the chat viewport does not scroll
- An agent question shows its text three times (section "The agent asks", card heading, card reason line), as the old page did.

### wiring

- `jobs/schedule.rs#stale_schedules` (TS `lib/health.ts#staleTasks`): A schedule that never started is never stale: a worker that never ran leaves `/api/health` green. Fix: Answer 503 when no schedule started within 5 minutes of the server's start
- `jobs/worker.rs` (TS `retries: 0`): A failed schedule waits for its next cron time, a failed job is never tried again. Fix: Retry a job with back-off before it stays `failed`
- `api/shell.rs#select_workspace` (TS `selectWorkspace`): An unknown slug answers 204 like a known one. Fix: Fine for the switcher; 404 would tell a stale tab
- `jobs/schedule.rs#start_schedule` (not in the TS: it kept `max(completed_at)` and `min(created_at)` apart): `schedules.last_finished_at` holds the first start until the first completion: a schedule that never completed reads as finished once. Staleness is right, any other reader of the column is misled. Fix: Add `schedules.first_started_at`
- `jobs/handlers.rs#resync_knowledge` (TS `resyncKnowledge`): Only the first 1000 live Workspaces are indexed, without a word. Fix: Page through all
