# Behaviour changes

Deliberate differences to the TypeScript version that a user, operator, agent or forge can notice. Each entry says what changed, why, and where to revert it. Changes of code structure alone are not listed. The heading names the area of the port. Paths are under `crates/`; `server/` means `server/src/`. Owner decisions of 2026-12-22: Rust core with the React UI kept as a static SPA, a new reduced schema with a one-off import, everything on `main` ported, issues #624 and #562 designed for but not built.

## On purpose, decided for the port

| What | Why | Revert |
|---|---|---|
| `advance` runs under a per-record advisory lock | Double merges were possible | `server/engine/advance.rs`, `Engine` advance through `db::with_record_lock` |
| One session mechanism: opaque cookie `bauherr-session`, `sessions` table, 14 days. Everyone signs in once after the cutover | Replaces Payload's signed tokens | `server/auth/sessions.rs` |
| Passwords are argon2id; imported PBKDF2 hashes are re-hashed at sign-in | Stronger hash | `server/auth/password.rs`, `login.rs#rehash` |
| Personal API keys are not imported | Re-issued by hand | `server/import/tables.rs` |
| Scheduler: cron table in code, one loop in the worker, tick under an advisory lock | Replaces the Payload job queue | `server/jobs/schedule.rs`, `worker.rs` |
| `npx bauherr` is replaced by subcommands of the binary, run from the image | No Node on the host | `server/cli/mod.rs` |
| Schema contradictions (`NOT NULL` with `ON DELETE SET NULL`) are fixed | The old rule could not run | `server/migrations/0001_init.sql` |

## Sign-in and accounts (auth)

| What | Why | Revert |
|---|---|---|
| No session answers 401, a wrong role 404 | The API contract | `server/api/extract.rs` |
| Redirects are 302, not 307 | The API contract | `server/api/auth.rs` |
| Signing out ends every session of the account, password sessions too | One session table | `server/api/auth.rs#logout` |
| The per-account sign-in queue is gone; only the IP limit answers 429 | A session is one row now | `server/auth/login.rs` |
| The OIDC state cookie holds `state.nonce.verifier`, not JSON | All three are URL-safe | `server/auth/oidc/flow.rs` |
| An ID token may use any algorithm the provider lists, HS256 included | Library behaviour | `server/auth/oidc/flow.rs` |
| A standard ID token claim of an unexpected JSON type fails the sign-in | Library parses the claims | `server/auth/oidc/claims.rs` |
| OIDC is on even when `PUBLIC_URL` is not set (default used) | The default hides "not set" | `server/auth/oidc/mod.rs#missing`, `server/config.rs` |
| A failed ID token check drops the cached discovery document | Key rotation heals without restart | `server/auth/oidc/flow.rs` |
| Sign-in with an empty body answers 400 with a sentence | Was a 500 page | `server/api/auth.rs` |
| A page address the signed-in account may not see answers 200 with the SPA's not-found page; the API still answers 404 | The server serves `index.html` for every page | `web/src/router.tsx` |
| Two racing account writes: the second gets 409 | Was a validation error on `id` | `server/auth/people.rs#update` |

## Install and CLI (cli, wiring)

| What | Why | Revert |
|---|---|---|
| New installs get `SECRET_KEY` and `ENCRYPTION_KEY`; `PAYLOAD_SECRET` is read as a fallback | Name of the old framework | `server/cli/render.rs` |
| Project name hash is SHA-256, not SHA-1; an existing install keeps its stored name | No SHA-1 dependency | `server/cli/render.rs` |
| Secrets of an installed stack come from the dotenv file; the `bauherr-secrets` volume is gone; no `poller` service | One worker does the polling | `server/cli/compose.yaml` |
| `init` and `upgrade` run `up -d --wait --remove-orphans` | Removes the old `poller` | `server/cli/mod.rs` |
| `serve` does not migrate | Compose runs `bauherr migrate` first | `server/main.rs` |
| A schedule that never started is due at its first cron time; after a pause it runs once | Payload queued the next time at start | `server/jobs/schedule.rs` |
| A handler is cut off after 60 minutes; a job that lost its lease three times fails | No timeout before | `server/jobs/worker.rs` |
| Failed jobs are deleted after 7 days | Table would grow | `server/jobs/handlers.rs` |
| A hook policy that does not parse exits 2 (blocks the call) | Any other code lets it through | `server/main.rs`, hook command |
| Logs are JSON lines on stdout; `LOG_LEVEL` is a `tracing` filter | Replaces pino | `server/main.rs` |
| `bauherr-ws` cookie is `Secure` under https | Consistency | `server/auth/cookies.rs#set` |
| Dropped variables: `BAUHERR_TEST_BUILD`, `BAUHERR_TEST_SCHEMA_READY`, `BAUHERR_ENABLE_ADMIN`, `NODE_ENV`, `SESSION_TTL_S`, `OTEL_ENABLED`, `MAX_LOGIN_WAITERS` | No counterpart | `server/config.rs` |
| Payload `/admin` and the generic REST and GraphQL APIs are gone | Payload is gone | not revertible by a switch |
| The gateway UI compose profile and the `/-/gateway/config_dump` proxy are gone | Not ported | `server/cli/compose.yaml` |

## Settings (api-settings, settings)

| What | Why | Revert |
|---|---|---|
| Connection verify has a 10 s timeout and uses the normal retry policy | The zero-retry client is not reachable | `server/settings/connections.rs` |
| A form value that is not a string is refused with 400 | The app sends strings | `server/api/forms.rs` |
| Path ids that are no integer answer 404 | Typed ids | `server/api/settings/` |
| An unknown account answers `{error:"Not Found"}`, not 404 | Payload's message kept | `server/api/settings/people.rs` |
| A forge Connection cannot change its kind | The old form allowed it | `server/settings/connections.rs` |
| LLM Connection save and delete run the gateway steps inside the transaction; a gateway failure rolls back. A gateway error also refuses creating a Workspace | No half-written state | `server/settings/llm.rs`, `workspaces.rs#create` |
| Validation sentences are rewritten from Payload's English strings and may differ slightly | Payload is gone | `server/settings/form.rs` |

## Forges (forge-fake, forge-github, forge-gitlab, forge-kit, forge-read)

| What | Why | Revert |
|---|---|---|
| Merging never deletes the branch or retargets stacked pull requests from the driver | No caller asked for it | `forge/src/github`, `forge/src/gitlab/merge.rs` |
| Redirects are followed only within the same origin, also for paging links | A token must not leave the host | `forge/src/http/mod.rs` |
| A bad GitHub App private key fails when the client is built | Earlier error | `forge/src/github` |
| Concurrent callers share one installation token request | Fewer tokens | `forge/src/github` |
| A missing time reads as the Unix epoch, not an empty string | Typed timestamps | `forge/src/github`, `forge/src/gitlab/wire.rs` |
| A GitLab train refusal stays `Rejected`; a missing target branch is `NotFound` | Typed errors | `forge/src/gitlab/merge.rs` |
| GitLab relation entries that are not numbers are dropped | Ids are integers | `forge/src/gitlab` |
| A final 429 is reported as a rejection with status 429 | One error path | `forge/src/http/retry.rs` |
| An empty `apiUrl` counts as unset | Old passed `''` to the client | `server/forge_io` connector |
| The fake forge creates a repository on first read and returns errors as values | Test double only | `forge/src/fake` |

## Text rules and core (core-forge-text, core-intake-requests, core-retro-releases, core-views-runs, kernel)

| What | Why | Revert |
|---|---|---|
| Cuts by length never split a surrogate pair | Rust strings cannot hold half | `core/src/text/pull.rs` |
| Sort orders approximate `localeCompare`; non-ASCII may order differently | No ICU | `core/src/views/model_cost.rs`, `core/src/readiness` |
| Text limits count code points where the old schema library did | Same rule as before the port | `core/src/limits.rs` |
| Error sentences: model reply errors read `path: message`; unknown keys are listed sorted; refused record fields in field order | Different libraries | `core/src/requests`, `core/src/state.rs` |
| Label and option patterns follow Rust's Unicode case folding | Regex engine | `core/src/runs` |
| A reply holding an array where a nested object belongs is accepted in Retro parsing | Deserializer behaviour | `core/src/retro` |
| The short month name is `Sept`, as before | Listed to keep it on purpose | `core/src/retro` |

## Mirror, engine and store (mirror, spine, store, connect)

| What | Why | Revert |
|---|---|---|
| A database error during reconcile fails the source instead of being swallowed | Errors must show | `server/mirror/pulls.rs` |
| Hook numbers must be JSON integers; a connection id such as `1e2` answers 401 | Strict parsing | `server/mirror/hooks/`, `server/api/hooks.rs` |
| Search splits words slightly differently for combining scripts | Standard library classification | `server/mirror/search.rs` |
| Holds live in the forge writer: a held Connection is refused before any event | One place | `server/forge_io/writer` |
| A kept relation refused by a hold leaves `forge.write.failed` | The writer checks holds | `server/forge_io/writer` |
| Engine calls run on their own task, so a hung-up client does not cut off follow-ups | Node ran actions to the end | `server/engine/calls.rs` |
| Concurrent record work is bounded by half the pool | The lock holds a connection | `server/engine/mod.rs` |
| `expire_runs` advances every record and returns the first error afterwards | Old stopped at the first | `server/engine/submit.rs` |
| Restore reads the adopted pull request by kind | An issue of the same number could block it | `server/engine/archive.rs` |
| Merge failures hold the ticket only for forge errors | Refusals go to builder or owner | `server/engine/merge.rs` |
| A corrupt stored event or card reports a sentence with the record id | Was a raw validation dump | `server/store/events.rs` |
| Rank `NaN` or infinity is refused with a sentence | Same refusal, readable | `server/store/records.rs` |

## Runs, MCP and Runner (run-tools, runner-server, runner)

| What | Why | Revert |
|---|---|---|
| `GET` and `DELETE /mcp` answer 405 without a key check | No stream, no session | `server/mcp.rs` |
| A tool that fails inside answers `Something went wrong.` | A database message is not for the agent | `server/mcp.rs` |
| Invalid `initialize` or `tools/call` parameters answer one sentence; batches run one after the other; body read stops at 4 MiB | Simpler server | `server/mcp.rs` |
| One `claude` process per run with follow-up turns on stdin; turn and budget caps cover the whole run. Not verified against a real multi-turn run | Decided for the port | `runner/src/claude.rs`, start a session per turn |
| The hook prints `{}` for an allowed call, so allowed-tool lists still decide. Needs a check against the real CLI | An explicit allow may skip them | `runner/src/guards.rs` |
| Proof problems go to a fix turn; a second refusal submits the run as failed | No separate "refused" mark | `runner/src/work.rs` |
| All proofs of a verify run run first, then are stored at once | One call | `runner/src/proofs.rs` |
| A process still alive after the kill fails the run; no push token is asked | New safety check | `runner/src/group.rs` |
| A heartbeat without a step refuses a lapsed lease | One heartbeat call for seal and keep-alive | `server/runs/runner/` |
| A claim on a held Connection releases the run before cloning; preparation errors end inside the claim | Saves the clone | `server/runs/runner/` |
| A second submit reuses the pull request the first one opened | Looked up in the mirror | `server/runs/runner/` |
| Token, comment and proof calls check the lease first | Over the interface now | `server/runs/runner/` |

## Cost and import (gateway, import)

| What | Why | Revert |
|---|---|---|
| Per-run model cost columns are integers, rounded per run and model row: a request shared by three runs can count 0 | New schema | `server/migrations`, `run_model_cost`; `server/gateway/cost_store.rs` |
| An unset tier or unreadable key is "model unavailable"; only a missing gateway URL or key is "not connected" | Typed errors | `server/gateway/llm.rs` |
| The import stops before writing on rows the new schema cannot take, and skips rows whose Workspace or Product is gone | See [operations](../operations.md#import) | `server/import/validate.rs`, `checks.sql`, `tables.rs` |

## Views and pages (views-*, readiness-releases, refine-steer, requests-alerts, retro, intake, files-knowledge)

| What | Why | Revert |
|---|---|---|
| File content is bytes, not base64; rows without content are skipped | New column type | `server/attachments`, `server/conversations` |
| Upload refusals are API errors with a sentence; uploads share the record lock; an unsniffable body answers 415 | One lock, one error type | `server/attachments` |
| Knowledge of a source may use its own Connection; a database error while writing chunks marks the source failed | One forge lookup | `server/knowledge` |
| The adoption and sweep read limits from columns with defaults; without a writer a reminder is recorded but not posted | New schema, one writer | `server/intake` |
| Time windows are exact hours, not calendar days | As the old millisecond maths | `server/views` |
| A pull request closing two tickets resolves the same way every time | Ordered query | `server/views`, refs |
| Ticket views use the server clock; run role and status are fixed word lists | One clock | `server/views` |
| A repository list that fails answers `null` after 3 s | Page stays usable | `server/api/settings/` |
| Release notes: a model error falls back to plain notes and never answers 502 | As before | `server/releases/notes_store.rs` |
| Release claim lease is measured with the server clock | Testable | `server/releases/run_store.rs` |
| A release step fails on every error except an observing Product | As before | `server/releases/run.rs` |
| A failed refine turn is logged after the transaction rolled back | One error path | `server/refine/turn.rs` |
| Retro: a range is read from the form on the server; an empty edit is refused after the permission check; a form without Product or range answers neither field | Server reads the form | `server/retro`, `core/src/retro` |
| A chat stays "Sending to the factory" until the reply is on screen, then goes to the end of the thread (ticket chat and Brief chat) | The Rust server answers before the chat library starts its scroll; the old page ended there only because its request was slower | `web/src/components/inbox/use-outbox.ts`, `InboxThread.tsx` |
| A JSON body over 1 MiB answers 413 on every typed route | One body reader | `server/api/forms.rs` |
| An upload locks the record row in its transaction, not the advisory lock: uploads of one record still go one after the other, the advance is not waited for | No pool slot held twice | `server/attachments/store.rs` |
| An `X-File-Name` that does not URI-decode is stored with replacement characters | Was a 500 | `server/api/files/conversations.rs` |
| The admin seed reads all four inputs before writing, and the Admin also gets a membership of the Workspace | The script failed half way | `server/seed/admin.rs` |
| A workflow file with more than 100000 values once aliases are written out is refused | The YAML library copies every alias | `server/readiness/workflow.rs` |
