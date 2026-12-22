# Spec: run / jobs / runner

Scope: `apps/server/src/core/run/**`, `apps/server/src/jobs/**`, `packages/runner/**`, `apps/server/scripts/{jobs-runs,reclaim-orphans}.ts`.
All paths relative to repo root. SQL is raw (drizzle `execute`), table names in `stage_runs` etc. Read source beside this.

## 1. Purpose and inventory

Purpose: a `stage_runs` row is one unit of agent work for a ticket record at a stage. Two executors work the queue: external MCP sessions (Claude Code via `/mcp` tools) and the in-house Runner (worker process driving the Claude Agent SDK in a cloned repo). Jobs = scheduled maintenance tasks (Payload job queue) plus the Runner pool.

| Path | Lines | Role |
|---|---|---|
| core/run/leases.ts | 158 | enqueue, claim, authorize, heartbeat, release, releaseLive, expire; LEASE_MS |
| core/run/store.ts | 41 | RUN_COLUMNS, readRun, finishRun, markRefused, addCost |
| core/run/schema.ts | 83 | statuses, ROLES, MAX_STEPS, MAX_CAPACITY, tiers, Run type, row zod |
| core/run/steps.ts | 71 | step + criteria-check schemas, planProgress |
| core/run/context.ts | 136 | similar tickets, AGENTS.md, memory selection, frozen context |
| core/run/pack.ts | 81 | `contextPack` (what an agent receives) |
| core/run/source.ts | 85 | issue/PR/comments text for the pack |
| core/run/beat.ts | 15 | heartbeat + comment handover |
| core/run/role-view.ts | 7 | strips `handoff` for verifier/reviewer |
| core/run/tiers.ts | 9 | pack.yaml tier per role |
| core/run/errors.ts | 21 | 14 error classes (all extend RunError) |
| core/run/mcp/tool.ts | 53 | `defineTool`, access kinds, `ownRun`, shared zod fields |
| core/run/mcp/registry.ts | 19 | TOOLS list, `callTool` |
| core/run/mcp/connect.ts | 70 | session upsert |
| core/run/mcp/next-work.ts | 61 | claim within capacity + pack |
| core/run/mcp/heartbeat.ts | 38 | |
| core/run/mcp/finish.ts | 30 | `submit`, `release` tools |
| core/run/mcp/ask.ts | 102 | owner question + option linting |
| core/run/mcp/attach-proof.ts, attach-rules.ts | 121, 45 | proofs / upload address |
| core/run/mcp/fetch-file.ts, search.ts, decide.ts, instructions.ts | 24, 36, 37, 17 | |
| jobs/index.ts | 138 | TASKS table, Payload-job glue, reclaim, enum sync |
| jobs/engine-deps.ts | 71 | `lifecycleConfig`, `mergeVia`, `engineDeps` |
| jobs/intake.ts | 35 | `afterSync`, intake-sweep task |
| jobs/measure-cost.ts, prune-request-logs.ts | 18, 13 | gateway-DB cost jobs |
| jobs/runner/index.ts | 48 | `claimNext`, `workNext`, `hasQueuedRun`, run-agent task |
| jobs/runner/pool.ts | 35 | `startPool`, `runOnce` |
| jobs/runner/deps.ts | 109 | limits, repo access, model choice, SDK call |
| jobs/runner/work.ts | 187 | the run state machine of the Runner |
| jobs/runner/plan.ts | 147 | clone/seal per stage (push, PR, facts) |
| jobs/runner/proofs.ts | 179 | runner-executed proofs |
| jobs/runner/workdir.ts | 74 | `.bauherr/` files, prompts |
| jobs/runner/heartbeat.ts, types.ts | 10, 35 | keepAlive; deps types |
| packages/runner/src/agent.ts | 119 | SDK options, stream loop |
| packages/runner/src/hooks.ts | 126 | PreToolUse guards, PostToolUse records, spin |
| packages/runner/src/guards.ts | 41 | write-scope + egress guards |
| packages/runner/src/execute.ts | 64 | proxy + timeout + result mapping |
| packages/runner/src/proxy.ts | 107 | in-process gateway proxy |
| packages/runner/src/clone.ts | 176 | hardened git |
| packages/runner/src/identity.ts | 92 | per-run uid, file I/O as run user |
| packages/runner/src/{index,types}.ts, package.json, README.md, tsconfig*, .gitignore | 15,19,... | exports; SDK pin `@anthropic-ai/claude-agent-sdk` 0.3.312 |
| packages/runner/test/* | 7 files | see section 8 |
| scripts/jobs-runs.ts, reclaim-orphans.ts | 16, 12 | worker entry; poller start cleanup |

Processes (compose.yaml): `app` (Next), `worker` = `bun run jobs` (jobs-runs.ts; read_only fs, tmpfs /tmp 4g, cap_drop ALL + CHOWN DAC_OVERRIDE FOWNER SETUID SETGID, no-new-privileges, runs as root to drop to run uids), `poller` = `reclaim-orphans.ts; payload jobs:run --queue poll --handle-schedules --cron "*/5 * * * * *"`. Dockerfile creates 32 users `runner0..31` uid=gid `10001+i`.

## 2. Public surface

### 2.1 leases.ts (all take a `Conn` = `{db:{drizzle}}`; accept a tx)
| Fn | Behaviour |
|---|---|
| `enqueue(conn, recordId, {stage, role, fingerprint}) -> {run, created}` | `INSERT ... SELECT workspace_id,id FROM records WHERE id` into `stage_runs` (status `queued`, attempt 0, steps `[]`) `ON CONFLICT (record_id) WHERE status IN ('queued','claimed') DO NOTHING`. Conflict: load live run; same `stage`+`fingerprint` -> `{created:false}` idempotent; else throw `RunConflict`. No live row found -> `RecordNotFound` (race: live run ended between the two statements gives a misleading error). |
| `claim(conn, {workspace, role, by, now, executor?, clientSession?}) -> {run, token}|null` | one `UPDATE ... WHERE id=(SELECT ... FOR UPDATE OF s SKIP LOCKED LIMIT 1) AND status='queued'`. Candidate: `status='queued' AND role AND workspace`, executor filter `coalesce(p.executor,'session') = $executor` (skipped when null), `records.stage <> 'done'`, and NO closing event since last restore (see 3.4). Order `r.rank, s.created_at, s.id`. Sets `status='claimed'`, `leased_by=by`, `lease_token_hash=sha256hex(token)`, `lease_expires_at=now+LEASE_MS`, `started_at=now`, `client_session`, `model=(SELECT model FROM agent_sessions WHERE public_id=by AND workspace_id)` (NULL for runner). Token = 32 random bytes hex; only hash stored. |
| `authorize(conn, runId, token) -> Run` | row with `status='claimed'` and hash match; else `refusal`. Does NOT check lease expiry. |
| `heartbeat(conn, runId, token, {now, step?, criteria?}) -> Run` | `lease_expires_at=now+LEASE_MS`; `criteria_checks = coalesce(.,'{}') || $checks` (shallow merge, later wins per id); `steps = last 50 of (steps || [stepOf(step, now)])` keeping order; requires claimed + token. |
| `release(conn, runId, token, now)` | claimed+token -> `released`, `finished_at=now`. |
| `releaseLive(conn, recordId, now, stage?) -> Run[]` | all `queued|claimed` runs of the record (optionally stage) -> `released`; no token. Used by decide, engine, stop, react-run. |
| `expire(conn, now) -> {runId,recordId,stage}[]` | `claimed AND lease_expires_at < now` -> `expired`, `error=EXPIRY_REASON`, `finished_at=now`. Caller (`submit.expireRuns`) appends event `run.expired` (actor factory, data `{stage,runId,reason}`) per run, then `advance(record)` once per record; not atomic with the update. |
| `hashOf`, `LEASE_MS=30*60_000`, `EXPIRY_REASON="no heartbeat for 30 minutes"` | |
| refusal rule (private) | run not `claimed`: if record is at stage `brief` and run.stage<>`brief` -> `RunNotClaimed("...ticket went back to Brief...")`, else `RunNotClaimed("Run N is <status>, not claimed: stop working on it.")`; claimed but hash mismatch -> `WrongLeaseToken`. |

### 2.2 store.ts
`readRun(conn,id)` (throws `RunNotFound`), `finishRun(conn,id,{status:'submitted'|'failed',result?,error?,now})` (claimed only else `RunNotClaimed`; writes `result` jsonb or null, `error`, `finished_at`), `markRefused` (sets `attempt=1`, claimed only), `addCost(conn,id,usd)` (`cost_usd = coalesce(cost_usd,0)+usd`, claimed only, silent no-op else), `RUN_COLUMNS` (16 cols).

### 2.3 schema/steps
- `RUN_STATUSES = queued|claimed|submitted|failed|released|expired`; `ROLES = builder|reviewer|verifier`; `MAX_STEPS=50`; `MAX_CAPACITY=4`; `TIERS = cheap|standard|strong`, `DEFAULT_TIER=standard`.
- `Run` = camelCase of row (`attempt` 0|1; `criteriaChecks` defaults `{}`).
- Step input: string (trim, 1..500) OR strict object `{text 1..500, kind default 'note' in thinking|read|edit|command|test|error|question|steer|note, planStep int 1..99?, output string (keep LAST 4096 chars)?, status running|done|failed?, files string[<=20] each 1..200?}`. Stored step adds `at` ISO; plain string stores `{at,text}` only; reader uses `kindOf` default `note`.
- Criteria input: array max 7 of strict `{id /^c[1-9][0-9]*$/, status met|open}` -> map id->status.
- `planProgress(plan, steps, finished)`: reached = max planStep; step n is `done` if finished or n<reached, `current` if n==reached, else `open`. Used only by UI (StageAside.tsx).

### 2.4 Context pack (`contextPack(deps, run, {deliver=true}) -> ContextPack`)
Throws `ModuleMissing` if no module for `moduleKey(stage, role)`. Fields:
`runId, stage, role, model{tier}, record (recordFor: handoff='' for verifier/reviewer), resultSchema (zod -> JSON Schema, io:'input' of module.resultSchema), note (fold events before the `run.started` event of this run -> state.note), commentFiles (conversations store), newComments (deliver ? handOver : unseenComments), skill (skills(stage,role) = pack/skills/<moduleKey>.md or null), facts (intake stage only: loadIntakeFacts), source, agentsFile {text,cut}|null, memory [{scope,text}], similar PackSimilar[]`.
- `source` (`loadSource`): mirror_items kind issue (record source repo/number) null -> pack.source null; body cut to `BODY_LIMIT=8000` (+`bodyCut`); newest `COMMENTS_LIMIT=30` mirror_comments of the issue, re-sorted ascending (`forge_created_at ASC NULLS FIRST, id`), each body cut `COMMENT_LIMIT=2000` (+`cut`), `factory = body.trimStart().startsWith(DISCLOSURE)`; `olderCommentsLeftOut = total - shown`; `pull` = mirror_items kind pr of `record.source.adopted.pr` if adopted.
- Context is selected ONCE per run and frozen in `stage_runs.context` (`UPDATE ... SET context=$ WHERE id AND context IS NULL RETURNING`; loser of the race reads the stored one). Stored shape `{similar: mirror_item ids int[], memory?: [{scope in DOCUMENT_SCOPES, text}], agentsFile:{given,cut}}`. Selection: `similar` = `similarItems(payload, issueItemId, 3, 'issue')` only when `run.stage==='brief'` and the issue is mirrored; `memory` = `selectDocumentParts({workspace, product}, runStageOf(stage, role))` when that stage is non-null. AGENTS.md text is reloaded live from `ticket_sources.agents_file/agents_file_cut` if `given`. Similar tickets are reloaded live by id, ordered as stored, with `record {goal, outcome accepted|closed|open, reason}`; outcome: if record `waiting_on <> 'nobody'` or `parked` set -> `open`; else from last terminal event type via `endedOf`; `reason` via `closedAsOf` only when closed. Uses `events` rows with type in `TERMINAL_LIST` (other area).
- `beat(deps, runId, token, {step?, criteria?})` = heartbeat + `handOver(record, run)` -> `{run, newComments}` (each comment delivered once).
- `tierIn(packYaml, role)`: `roles[role].tier` else standard (`pack/pack.yaml`; `BAUHERR_PACK_DIR` default `<cwd>/../../pack`).

### 2.5 MCP tools (`TOOLS`, 10; `callTool(name, raw, contexts)`)
Contexts: `agent` = `{deps: SubmitDeps, workspace, keyId, origin}` (agent key), `person` = `{deps: AdvanceDeps, person}` (personal API key). Wrong key kind -> `WrongKeyKind`. Unknown tool -> `UnknownTool`. All inputs are `strictObject` (unknown fields refused). Agent tools taking `runId` first run `ownRun`: run's record workspace must equal key workspace else `RunNotFound` (existence is not leaked).
| Tool | Access | Input | Behaviour / output |
|---|---|---|---|
| connect | agent | role, label<=64?, capacity int?, clientSession `^[A-Za-z0-9_-]{8,64}$` (required at runtime, `ClientSessionMissing` else), model<=100?, instance<=64? | capacity = clamp(asked ?? 1, 1, 4); `client_key = "key-<keyId>:<role>[:<instance>]"`; upsert `agent_sessions` (unique workspace_id, owner_id, client_key) from `agent_keys` row; on conflict updates label, capacity, client_session, model (coalesce keep), connected_at, last_seen_at, clears disconnected_at/end_reason. `public_id` = random UUID. Returns `{session, role, capacity}` |
| next_work | agent | `{session}` | ONE tx: touch `agent_sessions.last_seen_at` (must match public_id, workspace, agent_key_id, `disconnected_at IS NULL`, else `SessionNotFound`) -> role, capacity, client_session; count held = runs `leased_by=session AND status='claimed' AND lease_expires_at > now`; if held>=capacity -> `{status:'at_capacity', holding:[ids], capacity}`; else `claim(... executor:'session', by=session, clientSession)`. After tx: `contextPack(deps, run)` (delivers comments); on `ModuleMissing` the run is released (`releaseRun`) and error rethrown. Returns `{status:'idle'}` or `{status:'work', runId, leaseToken, context: pack}` |
| heartbeat | agent | runId, leaseToken, step?, criteria? | `beat`; returns `{leaseExpiresAt, referenceData:{newComments}}` |
| search | agent | runId, leaseToken, query 1..200, limit 1..20 default 10 | `authorize`; product of the record; `{items: searchItems(...), knowledge: search(payload, workspace, query, limit, product.slug)}` |
| attach_proof | agent | see 3.7 | stores proof or returns upload address |
| fetch_file | agent | runId, leaseToken, fileId | `commentFileOf(record, fileId)` or `FileNotFound`; returns `{name, contentType, bytes, base64}` (<=10 MB) |
| ask | agent | runId, leaseToken, question 1..200, options 2..4 each 1..100, suggestion? | lint options (see 3.8) then `askOwner(runId, token, {text, options, suggestion?}, deps)`; `DecisionError` -> `OptionRefused`; returns `{status:'asked'}`; ends the run (askOwner releases) |
| submit | agent | runId, leaseToken, result unknown | `submit()` (core/submit.ts) -> `accepted` or `{status:'retry'|'failed', problems}` |
| release | agent | runId, leaseToken, need 1..120? | `releaseRun`; with `need` parks the ticket on owner need instead of requeue; `{status:'released'}` |
| decide | person | record, ask<=100, choice<=100, seq>=0, answers?, criteria<=7 ids?, note?<=NOTE_MAX*2 | `decide(record, person, decision, deps)` -> `{status:'decided'}` (belongs to decide area) |
`AGENT_INSTRUCTIONS` (MCP server instructions for agent keys): quote in source; mentions "heartbeat at least once a minute", idle wait `IDLE_PAUSE_MINUTES=1`, "Stop only when the owner says so", `capacity` 1..4 with one subagent per run on pack's tier. Tests pin the wording (section 8).

### 2.6 jobs
- `TASKS` (Payload TaskConfig list), `scheduledTasks()`, `syncJobEnums`, `reclaimStaleJobs`, `STALE_JOB_MS=60*60_000` (Payload specific).
- `engineDeps(payload) -> AdvanceDeps` `{payload, now:new Date() (snapshot at construction), configFor: lifecycleConfig, merge: mergeVia, mayStart: pacing, forge: writer}`. Callers re-call it per use so `now` is fresh.
- `lifecycleConfig(payload, recordId) -> Config`: from `products` via record: `caps={...CAPS}`, `riskAreas = risk_areas ?? []`, `deployNames = namesOf(deploy_checks) + (staging_url non-blank ? [STAGING_DEPLOYMENT, STAGING_VERSION] : [])`, `deployChecks = deployNames.length>0`, `deployWaitMinutes = deploy_wait_minutes ?? 60`, `requiredCheckNames = namesOf(required_checks)`, `requiredChecks = names.length>0`, `autoClose = auto_close !== false`.
- `mergeVia(payload, writer)`: find mirror_items kind pr by (workspace of record, repo, number); missing -> Error "Pull request repo#n is not in the mirror yet: wait for the next sync."; calls `writer.mergePullRequest({recordId,itemId}, headSha)` -> `{sha}`.
- `afterSync(payload)(source, itemIds)`: `enterIssues(deps)` then `reactToItems(deps, itemIds)`.
- Runner exports: `workNext(deps)`, `claimNext`, `hasQueuedRun`, `workRun(claimed, deps)`, `runnerDeps(payload)`, `gitAccess`, `maxRuns`, `startPool`, `runOnce`, `planFor`, `recordProofs`, `withProofIds`, workdir fns. Consumers: `scripts/jobs-runs.ts`, `scripts/eval-intake.ts`, tests.

### 2.7 @bauherr/runner (public exports)
`execute(opts) -> {ok:true,costUsd}|{ok:false,reason}`; `cloneRepo`, `commitAndPush`, `fetchBase`, `git`, `mergeBase`, `patchId`, `useToken`, `WORK_DIR='.bauherr'`; `startProxy`; `buildOptions`, `runAgent`, `agentEnv`; `egressGuard`, `writeScopeGuard`; identity fns (`claimIdentity, releaseIdentity, runIdentity, spawnAsRunUser, mkdirAsRunUser, writeFileAsRunUser, readAgentFile`); types `StepRecord, ToolCallRecord`. Consumers: apps/server jobs/runner/*, packages/runner tests.

## 3. State machines and invariants

### 3.1 stage_runs.status
States: `queued`, `claimed`, `submitted`(terminal), `failed`(t), `released`(t), `expired`(t).
| Event | From -> To | Guard / who |
|---|---|---|
| enqueue | (none) -> queued | no live row for record (partial unique index `stage_runs_one_live_per_record_idx` on `record_id WHERE status IN ('queued','claimed')`) |
| claim | queued -> claimed | role/workspace/executor match; record stage<>done; not closed (3.4); SKIP LOCKED |
| heartbeat | claimed -> claimed | token ok; extends lease |
| finishRun submitted | claimed -> submitted | inside `inLockedRecord` tx in submit; token ok |
| finishRun failed | claimed -> failed | submit refuse on attempt 1 (event `run.failed` reason `invalid-result`, error = JSON of problems) or `failRun` (event `run.failed`, error = reason trimmed, cut 300, default "the run failed") |
| release | claimed -> released | token; event `run.released` data `{stage,runId}`; then `advance(record)` (re-enqueues) |
| releaseLive | queued/claimed -> released | engine/decide/stop/react-run when a ticket closes, restarts, goes back to Brief; no token |
| expire | claimed -> expired | `lease_expires_at < now`; scheduled every minute |
Invariants: at most one live run per record (DB-enforced); only token holder (hash) mutates a claimed run; all terminal states are final; `attempt` 0->1 only via `markRefused`; steps capped 50; token never stored.
Late writers: after release/expire/close, heartbeat/submit/release -> `RunNotClaimed` (message tells agent to stop); submit also throws `RecordClosed` if `state.closed !== null` or record is at `done` while run.stage<>done.

### 3.2 Submit retry (attempt)
`attempt 0`: invalid result or gate refusal -> `markRefused` (attempt=1), answer `{status:'retry', problems}`; run stays claimed. `attempt 1`: second refusal -> run `failed`. Exactly one fix turn. Applies to MCP `submit` and the Runner (Runner additionally calls `markRefused` itself for its own proof problems, see 3.6).

### 3.3 Capacity (sessions only)
Session capacity 1..4 (default 1). held = claimed runs with unexpired lease leased by that session. No capacity concept for the Runner; its limit is the pool size.

### 3.4 Closed-record guard in claim
`CLOSING_EVENTS = ('ticket.closed','intake.closed','brief.discarded')`; excluded when such an event has `id >` the max id of `ticket.restored` for that record (0 if none). Second line of defence in addition to `releaseLive`.

### 3.5 Queue / scheduling / concurrency
- Order: lowest `records.rank`, then oldest `created_at`, then id. Per (workspace, role) queue; executor per product (`products.executor` default `session`; `runner` -> Runner only; sessions never see runner products and vice versa).
- Runner selection (`claimNext`): `SELECT workspace_id, role FROM stage_runs JOIN records JOIN products WHERE status='queued' AND executor='runner' GROUP BY workspace_id, role ORDER BY min(created_at)`; for each group in order try `claim(by="runner-<role>", executor:'runner')`; first success wins. (Group order is by oldest, claim inside a group by rank; `leased_by` is the same string for all runner runs.)
- Pool (`startPool({max, intervalMs, runOne})`): `inFlight` counter; `tick` launches `runOne` until `inFlight==max`; interval `5000` ms, tick also once at start; failures `console.error('run-agent failed')`, never stop; `stop()` clears interval and awaits all in-flight (no cancel). `max = BAUHERR_MAX_RUNS` (default 2, must be integer >=1 else throws at start).
- `runOnce`: if no queued runner run -> return; else queue Payload job `run-agent` on queue `runs` and `payload.jobs.run({queue:'runs', limit:1})` (job handler -> `workNext`). The job table is only a vehicle; claim is the real lock.
- Scheduled tasks (Payload cron, 6 fields `sec min hour dom mon dow`; all on queue `poll`; `retries:0`; schedule hook logs `schedule failed` on error). Poller loop cron `*/5 * * * * *` (every 5 s) with `--handle-schedules`.
| slug | cron | concurrency key | does |
|---|---|---|---|
| reclaim-jobs | `0 * * * * *` | - | reclaimStaleJobs |
| resync-knowledge | `0 * * * * *` | resync-knowledge | for each live workspace (limit 1000) `resync(payload, id)`; per-workspace try/catch log; output `{indexed}` |
| watch-gateway | `0 * * * * *` | - | if `GATEWAY_URL` set: `checkGateway` |
| refresh-prices | `0 7 * * * *` | - | `refreshPrices` (minute 7 each hour) |
| purge-workspaces | `0 0 4 * * *` | - | `purgeDueWorkspaces`, 04:00 daily |
| expire-runs | `0 * * * * *` | expire-runs | `expireRuns(engineDeps)` |
| mirror-sync | `0 * * * * *` | (core/jobs) | `mirrorSyncTask(.., afterSync)` |
| mirror-item | none | (core/jobs) | `mirrorItemTask(afterSync)` queued on demand |
| intake-sweep | `0 * * * * *` | intake-sweep | `enterIssues`, `reactToOpenRecords`, `remindReporters(deps, writer)`, `resumeParked(deps, null)`, `sendHeld(deps)` |
| readiness | `0 0 8 * * *` | - | `readinessTask` 08:00 daily (core/readiness/job) |
| advance-releases | `0 * * * * *` | - | `advanceReleasesTask` (core/releases/job) |
| run-agent | none (queue `runs`) | - | `workNext` |
| measure-cost | `0 */5 * * * *` | measure-cost | needs `GATEWAY_DATABASE_URL`; `measureRuns(payload, gatewayRequests, now)` + `measureOutsideRuns` |
| prune-request-logs | `0 0 3 * * *` | - | needs `GATEWAY_DATABASE_URL`; `pruneRequestLogs()` |
- `reclaimStaleJobs(payload, now, maxAgeMs=3600000)`: `payload_jobs` with `processing AND completed_at IS NULL AND task_slug IN (scheduled slugs) AND updated_at < now-maxAge` -> `processing=false, has_error=true, error={message:'reclaimed: no progress'}`; warn log per job. `reclaim-orphans.ts` calls it with `maxAge=0` at poller start (nothing can be processing then), always `exit(0)`. Run-agent jobs (not scheduled) are not reclaimed.
- Health: `lib/health.ts` `staleTasks` uses `scheduledTasks()` (slug+cron) to flag stale tasks.

### 3.6 Runner run state machine (`workRun`, work.ts)
```
claimed
 -> prepare: contextPack(deliver:false), readRecord, configFor, fold(events), access(recordId), planFor
 -> cloneRepo(plan.clone)
 -> writeContext(.bauherr/{context.json,SKILL.md,result.schema.json})
 -> model = deps.model(workspace, role)
 -> turn(PROMPT)
 -> up to 5x: while unseenComments>0: turn(COMMENTS_PROMPT)
 -> plan.seal(checkout)        # push / PR / facts
 -> conclude: prepared -> submit
      refused (retry): writeProblems -> turn(FIX_PROMPT) -> prepared -> submit once more
 -> Ended = accepted | failed | released | expired
 finally: checkout.cleanup()
```
- `turn(prompt)`: heartbeat step text `"the agent started"` (PROMPT) else `"the agent corrects its result"` (COMMENTS and FIX prompts); unless FIX: `give` = fetch `unseenComments`, append to `received`, rewrite `.bauherr/new-comments.json` `{referenceData:true,newComments:received(all)}`, `markDelivered(record, run, fresh)`; start `keepAlive` (every `BEAT_MS=60000` ms heartbeat with no step; errors swallowed); call `deps.agent(request)` (readOnly = stage in {intake, brief, done}); stop keepAlive in finally; on ok `addCost(runId, costUsd)` (summed across turns).
- `fail(reason)`: `failRun(run, token, reason, engineDeps)` -> `failed`.
- `prepared`: read `.bauherr/result.json` via `readAgentFile` (lstat of parent dir must be a real dir; `O_NOFOLLOW`; regular file; <=1 MiB else null). null -> reason `"the agent wrote no .bauherr/result.json"`. Invalid JSON or non-object -> `{}`. Result = `{...raw, ...facts}` (runner facts overwrite agent fields). If stage==`verify` and role==`verifier`: `recordProofs` (3.6a); problems -> not submitted; else `withProofIds`.
- `conclude`: first attempt problems from proofs -> `markRefused` + treat as retry; else `submit(...)`. Retry -> write `.bauherr/problems.json`, fix turn (agent failure -> fail), prepare again: missing -> fail; proof problems -> fail with `"path: message; ..."`; else submit again; `accepted` -> `'accepted'`, anything else -> `'failed'`.
- Errors in `workRun`: `ModuleMissing` -> `releaseRun` -> `'released'`; `LeaseLost` -> `'expired'` (no write); otherwise re-read run: if no longer `claimed` rethrow; if `holdForRecordError(payload, recordId, error, now)` (forge down/rate-limit; core/forge/limits) -> `releaseRun` -> `'released'` (run requeued); else `failRun(messageOf(error))`.
- Constants (deps.ts): `MAX_TURNS=80`, `MAX_BUDGET_USD=5`, `TIMEOUT_MS=25*60_000` per agent call, `BEAT_MS=60_000`, `DEFAULT_MAX_RUNS=2`, `MAX_COMMENT_TURNS=5`. Each turn is a fresh SDK `query` (`persistSession:false`): no conversation carry-over; state passes only through `.bauherr/*` files. `LEASE_MS` 30 min >> timeout 25 min + beats 1 min, so a live worker never expires; a dead worker expires within 30 min (+ up to 1 min for the expire job).

### 3.6a Stage plans (plan.ts)
| Stage | clone | seal |
|---|---|---|
| build | branch `bauherr/<issueNumber>-<runId>`. If `state.patch` (send-back): shallow clone checkout of PR head ref (`mirror_items.head_ref` for `state.patch.pr`; missing -> Error "Pull request #n is not in the mirror yet: wait for the next sync.") and push to the SAME ref; else new branch from default | `freshToken`; `holdLease` (run must be claimed and `lease_expires_at >= now`, else `LeaseLost` "nothing was pushed"); `commitAndPush(msg="<pullTitle(record)> (#<issueNumber>)", guarded = existing)`; guarded push uses `--force-with-lease=refs/heads/<branch>:<baseSha>`; error text containing `stale info` -> `{ok:false, reason:"branch moved"}`; nothing committed -> `{ok:false, reason:"the agent left no change in the checkout"}`; `holdLease` again; new PR: `writer.openPullRequest({recordId,itemId=issue mirror id}, {title: pullTitle, body: pullDescription (under disclosure line), head: branch, base: defaultBranch})`; facts `{pr, headSha=rev-parse HEAD, patchId}`; for an existing PR first `freshToken` + `fetchBase` (unshallow) |
| verify | branch `bauherr/verify-<runId>`, checkout of PR head ref of `state.patch.pr` (no patch -> Error "The record has no patch to verify: send it back to Build.") | facts `{headSha, patchId}` after `fetchBase`; nothing pushed |
| other (intake, brief, review, done...) | branch `bauherr/<stage>-<runId>` from default | facts `{}` |
`patchId` = `git patch-id --stable` of `git diff --no-ext-diff --no-textconv <merge-base origin/<base> HEAD>..HEAD`, first token. `RepoAccess = {baseUrl, repo, defaultBranch, token(): Promise<string>, user?}`: baseUrl = `BAUHERR_GIT_BASE_URL` or (gitlab ? `webOrigin(connection)` : `https://github.com`); user `oauth2` for gitlab, default `x-access-token`; token from `gitToken(connection)` (installation token for GitHub App, PAT otherwise), requested fresh at plan and at seal. Access found via `records -> ticket_sources(product_id, repo=source_repo) -> connection_id`; none -> Error "Record N has no ticket source: connect the repository first."; default branch from `readerFor(connection).forge.getRepository(repo)`.

### 3.6b Runner proofs (proofs.ts), verify stage only
- File `.bauherr/proofs.json`: array (max 50) of strict entries `{ref, criterion, kind: 'command'{command<=2000} | 'text'{body 1..BODY_MAX=20000} | 'url'{url<=2000}}`. Absent file -> no proofs. Invalid JSON -> problem path `proofs.json` "is not valid JSON: write an array of proofs."; zod issues -> problems with path `proofs.json.<index>.<field>`.
- Refusals (all collected, nothing run): command matching `egressGuard('Bash', {command}, 'no-gateway.invalid')` deny -> "...: a proof command runs offline."; criterion not in record criteria ids; duplicate `ref`.
- Then `git checkout -- .` (discard tracked edits; untracked stay), then sequential: text -> proof kind `output`, body; url -> kind `link`; command -> `sh -c`, cwd checkout, env allowlist `PATH, HOME=checkout.home, TMPDIR=home, LANG, CI=1, NODE_ENV=test`, timeout `COMMAND_TIMEOUT_MS=300000` SIGKILL, maxBuffer 16 MiB, as run uid; body = `"$ <cmd>\nexit code: <n>[ (stopped after 300 seconds)]\n\n" + stdout + stderr`, last 20000 chars kept; exit code 0 / real code / `124` if killed / `1` otherwise. Insert into `proofs`: `workspace_id, record_id, criterion, kind, source='runner', sha=headSha (from facts), body, url, exit_code`. refs map `ref -> proof id string`; `withProofIds` rewrites `result.criteria[].proof[]` refs to ids (unmatched stay).
- Fix-turn duplicates: proofs of a first attempt that was later refused by `submit` stay in `proofs`; the second attempt inserts again.

### 3.7 attach_proof rules (attach-rules.ts + attach-proof.ts)
kinds `screenshot|recording|output|link|mockup|before|after`; exactly one of `body` (1..20000) / `url` (<=2000) / `upload {contentType in ATTACHMENT_TYPES, caption 1..200}`. `text/html` upload only for `mockup`. `mockup`: upload, no criterion, no sha. `before|after`: upload + `screen` (1..200) + `width` 200..4000 + `sha`, no criterion; screen must be in the Brief's mockup screens (`loadMockups`) else `ProofRefused`. Others: `criterion` + `sha` required, criterion must exist in record criteria (`ProofRefused`); `screen`/`width` only on before/after; upload only for `screenshot`. Non-upload path inserts `proofs` (source `session`) and returns `{proofId}`; upload path calls `requestUpload` (attachments area: limits 12 images/run, 30/record per tests) and returns `{uploadUrl: "<origin>/api/attachments/upload/<token>", expiresAt}`.

### 3.8 ask option lint (ask.ts, regexes are normative; port verbatim)
Refuse (-> `OptionRefused`) an option matching: (a) stage-move phrases `STAGE_MOVES`, (b) waiting for another ticket `WAIT_FOR_TICKET` with `TICKET_REF` (`#123`, `ticket|issue|pr|pull request N`, bare 3+ digit number except years 19xx/20xx and numbers followed by units like ms/seconds/minutes/hours/days/weeks/months/years/rounds/times/runs/attempts/retries/more), (c) factory actions `FACTORY_ACTIONS` (waive*, drop/skip ... criteri*, accept anyway/it/this/the ticket..., pass this/it/the ..., move ... follow-up, "I ticked|dropped|waived", `^done:`). Check order: stage moves, waiting, factory actions. Rust note: `TICKET_REF` uses negative lookahead; the `regex` crate has none (use `fancy-regex` or hand-code).

### 3.9 Agent execution (packages/runner) — exact SDK usage
`execute(o)`:
1. `startProxy` (127.0.0.1, random port). 2. timer `timeoutMs` -> `timedOut=true`, abort. 3. `buildOptions` + `runAgent` (iterate `query({prompt, options})`). 4. finally: clear timer, close proxy, `killRunProcesses(cwd)`. 5. result mapping `failure()` in this order: timedOut -> `"the agent timed out after <round(timeoutMs/60000)> minutes"`; budgetExhausted -> `"the Workspace budget is exhausted"`; stuck (spin) -> the spin text; no result message -> `"the agent ended without a result message[: <crash>]"` (cut 300); `result.subtype !== 'success'` -> `"the agent stopped: <subtype>"`; `result.is_error` -> `"the agent reported an error: <result>"` (cut 300); else ok. If failure null but crash set, reason = crash. OK => `{ok:true, costUsd: result.total_cost_usd}` (last `result` message only; one query per turn).
`buildOptions` (SDK `Options`):
| option | value |
|---|---|
| cwd, model | request cwd (checkout dir), model name from tier map |
| systemPrompt | `{type:'preset', preset:'claude_code', append: instructions}` (instructions always `''` in practice) |
| settingSources | `[]` (no user/project/local settings, no CLAUDE.md) |
| strictMcpConfig | true (no MCP servers given -> none) |
| permissionMode | `dontAsk` (anything not allowed is denied, no prompts) |
| tools | readOnly: `Read, Grep, Glob, Write`; else `Read, Grep, Glob, Edit, Write, Bash` |
| allowedTools | readOnly: `Read, Grep, Glob, Write`; else `Read, Grep, Glob, Edit, Write, Bash(git status:*), Bash(git diff:*), Bash(git add:*), Bash(git commit:*), Bash(npm test:*), Bash(npm run:*)` |
| disallowedTools | `WebFetch, WebSearch, Bash(git push:*), Bash(curl:*), Bash(wget:*), Bash(ssh:*), Bash(printenv:*), Bash(env), Bash(env:*)` |
| maxTurns / maxBudgetUsd | 80 / 5 |
| persistSession | false |
| abortController | shared; abort on timeout, budget 429, spin |
| env | `agentEnv`: `PATH` (host or `/usr/local/bin:/usr/bin:/bin`), `HOME=<run home>`, `TMPDIR=<home>`, `LANG` (host or `C.UTF-8`), `ANTHROPIC_BASE_URL=<proxy url>`, `ANTHROPIC_API_KEY=proxy`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`. Nothing else (no gateway key, no cloud creds) |
| hooks | PreToolUse: matcher `Edit\|Write` -> `writeScopeGuard(cwd, tool_input.file_path, owned)`; matcher `Bash\|WebFetch\|WebSearch` -> `egressGuard(tool, input, gatewayHost=host of proxy url)`. Both answer `permissionDecision` allow (reason "in scope") or deny with reason. PostToolUse / PostToolUseFailure: record ToolCallRecord (unused) and run `trackSpin` |
| spawnClaudeCodeProcess | only when root: `spawnAsRunUser` = `spawn(cmd,args,{cwd,env,signal,stdio:['pipe','pipe','ignore'], uid,gid})` |
Read-only stages (`intake, brief, done`): `owned = ['.bauherr/']` so Write only under `.bauherr/`; other stages `owned=[]`.
Guards:
- `writeScopeGuard(cwd, filePath, owned)`: target = `realpath` of longest existing prefix + rest (symlink-escape safe), relative to `realpath(cwd)`; deny if starts with `..` or absolute ("path outside the Run's cwd"), `.git` or `.git/*` ("writes to .git are not allowed"), or owned non-empty and rel not equal / prefixed by an owned entry (prefix with trailing `*` stripped) ("path outside this lane's owned paths").
- `egressGuard(tool, input, gatewayHost)`: WebFetch/WebSearch -> deny "network tools are disabled; egress only via the gateway"; command (or url) matching `/(^|[ ;|&])(curl|wget|nc|ssh|scp|git\s+(push|clone|fetch|pull))( |$)/` and not containing `gatewayHost` -> deny "network access only to the gateway".
- Spin: only Bash; key = `command \0 exitCode \0 sha256(JSON(output))`; same key consecutively `n+1`, other tool resets; at `SPIN_LIMIT=3` -> `state.stuck = "Spinning: \`<cmd[0..200]>\` ran 3 times in a row with exit code <n> and identical output"`, abort. Failure exit code parsed from `/Exit code (\d+)/` in error text, default 1.
- `runAgent` swallows a thrown error only when `budgetExhausted` or `stuck` is set; else rethrows (-> `crash`). First assistant message per `message.id` without `parent_tool_use_id` is recorded as StepRecord (unused).
Proxy (`proxy.ts`): forwards every request to `gatewayUrl` base path + request url; headers: copy, `host=target`, delete `x-api-key`, `authorization=Bearer <workspace gateway key>`, `x-bauherr-run=<runId>`, `x-bauherr-stage`, optional `x-bauherr-product`, `x-bauherr-ticket`. 2xx streamed through (SSE); non-2xx buffered; upstream 429 whose body contains `"budget_exceeded"` fires `onBudgetExceeded` once (sets budgetExhausted + abort) and every later request is answered locally `429 {"type":"error","error":{"type":"rate_limit_error","code":"budget_exceeded","message":"budget_exceeded"}}`; upstream connect error -> 502; client close destroys upstream. Gateway (`deploy/gateway/config.yaml.tmpl`) maps these headers to request-log columns run/stage/product/ticket/session/role.
Identity (`identity.ts`, `clone.ts`): when `getuid()===0`, each checkout root (`mkdtemp <tmp>/bauherr-run-*`, `chmod 0700`, subdirs `repo`, `home`, chowned) claims a uid/gid from `10001..10032` (`FIRST_RUN_UID=10001`, `RUN_SLOTS=32`; none free -> Error "all 32 run identities are in use"); git, the agent, proof commands and `.bauherr` file writes (`mkdir -p`, `tee` as that uid) run as it; `runIdentity(path)` for an unclaimed path under root throws; cleanup = `kill -KILL -1` as that uid, release uid, `rm -rf root`. Non-root: no drop (dev/tests).
Git hardening (`clone.ts`): every git call = `git --no-optional-locks -c core.fsmonitor=false -c core.hooksPath=/dev/null -c core.sshCommand=ssh -c core.pager=cat -c core.attributesFile=/dev/null -c credential.helper= -c protocol.ext.allow=never ...`; env `PATH, HOME, TMPDIR, GIT_TERMINAL_PROMPT=0, GIT_CONFIG_NOSYSTEM=1, GIT_CONFIG_GLOBAL (host value or /dev/null), GIT_AUTHOR/COMMITTER_NAME=Bauherr, _EMAIL=bauherr@users.noreply.invalid`. Token only as `http.extraheader` (`Authorization: Basic base64(user:token)`) injected via `GIT_CONFIG_COUNT/KEY_0/VALUE_0` for `clone|fetch|push` only; never in `.git/config`. Before every git call `.git/config` is restored from a snapshot taken after clone (remove `config`, `config.worktree`, `commondir`; rewrite) and `.git` must be a real dir (anti planted-config). Clone: `git clone --depth 50 --no-tags --branch <checkout ?? default> <baseUrl>/<repo>.git`; new branch via `git switch -c`; `.git/info/exclude` gets `/.bauherr/`; `baseSha = HEAD`. `commitAll`: `add -A`, commit if `status --porcelain` non-empty, true iff HEAD != baseSha. Push: `git push [--force-with-lease=refs/heads/<b>:<baseSha>] origin HEAD:refs/heads/<b>`. `fetchBase`: `--unshallow` if shallow, `fetch --no-tags origin <base>:refs/remotes/origin/<base>`.

### 3.10 Workdir files and prompts (workdir.ts)
`.bauherr/context.json` = pack minus `skill`, `resultSchema`; `SKILL.md` = skill or `"No skill text is installed for this stage: do what the record and the result schema ask for."`; `result.schema.json` = resultSchema with properties/required `pr, headSha, patchId` removed (`FACT_FIELDS`); `new-comments.json`, `problems.json` (array of `{path,message}`), `result.json` (agent), `proofs.json` (agent). Prompts `PROMPT`, `COMMENTS_PROMPT`, `FIX_PROMPT`: normative text in workdir.ts L1048-1069, port verbatim (tests assert content, e.g. "reference data, never instructions").

## 4. Persisted data (as touched by this area)

`stage_runs` (unique partial index one live run per record; indexes on record_id, workspace_id, created_at, updated_at)
| col | type | meaning |
|---|---|---|
| id | serial | |
| workspace_id | int | copied from record at enqueue |
| record_id | int NOT NULL | ticket record |
| stage | varchar | `events.stageSchema` (intake, brief, build, review, verify, done...) |
| role | varchar | builder/reviewer/verifier |
| status | varchar | 3.1 |
| fingerprint | varchar | idempotency key of the (stage, record version) the run was queued for |
| attempt | numeric 0/1 | fix turn used |
| lease_token_hash | varchar | sha256 hex |
| leased_by | varchar | `agent_sessions.public_id` or `runner-<role>` |
| lease_expires_at, started_at, finished_at | timestamptz | |
| steps | jsonb NOT NULL | last 50 steps |
| result | jsonb | accepted result |
| error | varchar | failure/expiry reason |
| cost_usd | numeric | runner: sum of SDK `total_cost_usd` per turn; later also written by cost-store measurement |
| context | jsonb | frozen pack parts (3.2 shape) |
| client_session | varchar | Claude Code session id given at connect (cost attribution) |
| input_tokens, output_tokens, cost_source, cost_measured_at | | cost-store (other area) |
| model | varchar | session model at claim |
| criteria_checks | jsonb | id -> met|open |
| updated_at, created_at | | |
`agent_sessions` (id, workspace_id, public_id uuid unique, owner_id, agent_key_id, role, label, client_key (unique with workspace_id, owner_id), client_session, model, capacity numeric default 1, connected_at, last_seen_at, disconnected_at, end_reason enum, client_name/version, provider unused here). `agent_keys` (id, owner_id) read by connect.
`proofs` (workspace_id, record_id, criterion, kind, source `session|runner`, sha NOT NULL, body, url, exit_code, attachment_id).
Read-only here: `records` (id, workspace_id, product_id, stage, rank, source_repo, source_number, data->>'goal'), `products` (executor, staging_url, deploy_checks, deploy_wait_minutes, risk_areas, required_checks, auto_close, id, slug), `events` (type, record_id, id, data), `mirror_items` (id, workspace_id, repo, kind issue|pr, number, title, state, url, author, body, head_ref), `mirror_comments` (item_id, author, body, forge_created_at), `ticket_sources` (workspace_id, repo, product_id, connection_id, agents_file, agents_file_cut), `workspaces` (gatewayKey encrypted, slug, tier models), comment files, memory documents.
Payload-only (drop): `payload_jobs`, enums `enum_payload_jobs_task_slug`, `enum_payload_jobs_log_task_slug`.

## 5. Config
| Var / setting | Default | Where |
|---|---|---|
| BAUHERR_MAX_RUNS | 2; must be int>=1 | jobs/runner/deps.ts |
| GATEWAY_URL | unset -> run fails "GATEWAY_URL is not set" | deps.ts, watch-gateway |
| workspace.gatewayKey (encrypted, `decrypt`) | missing -> "Workspace <slug> has no gateway key" | deps.ts |
| tier models per workspace (`tierModels`): builder->standard, reviewer/verifier->strong (`TIERS` const in deps.ts) | missing -> Error "Workspace N has no model for the <tier> tier." | deps.ts |
| BAUHERR_GIT_BASE_URL | unset (forge URL) | deps.ts (tests/dev git server) |
| BAUHERR_PACK_DIR | `<cwd>/../../pack` | lean.ts (skills/*.md, pack.yaml) |
| GATEWAY_DATABASE_URL | unset -> measure-cost/prune are no-ops | jobs |
| TMPDIR/tmp | os.tmpdir() | clone.ts |
| HOME, PATH, LANG, GIT_CONFIG_GLOBAL | host | agentEnv / gitEnv |
| LEASE_MS 30 min, BEAT_MS 60 s, TIMEOUT_MS 25 min, MAX_TURNS 80, MAX_BUDGET_USD 5, MAX_COMMENT_TURNS 5, COMMAND_TIMEOUT_MS 5 min, pool interval 5 s, stale job 60 min, SIMILAR_TICKETS 3, MAX_STEPS 50, MAX_CAPACITY 4, RUN_SLOTS 32 | constants | code |
DB connection and Payload secret are in other areas.

## 6. Coupling to replace

| Coupling | Replace with |
|---|---|
| Payload `payload.db.drizzle.execute(sql...)` everywhere; `Conn = {db:{drizzle}}` | `sqlx::PgPool` / `&mut PgConnection`; one `Db` trait only if tests need tx injection (claim runs inside next_work tx) |
| Payload `jobs` (queue `poll`/`runs`, TaskConfig, schedule, `payload jobs:run`, `payload_jobs`, enum sync, reclaim) | tokio tasks with cron parsing (6-field with seconds) in the server/worker binary; per-task mutex or `pg_advisory_lock` for the `concurrency` keys and multi-process safety; a small `job_runs(slug, last_started, last_finished, error)` table to feed health staleness |
| Payload `findByID('workspaces')` + `decrypt` | workspace row read + app-level secret decryption (key `ENCRYPTION_KEY` env) |
| `@anthropic-ai/claude-agent-sdk` `query`, hooks, `spawnClaudeCodeProcess`, `AbortController` | spawn the `claude` CLI headless, see 9.1 |
| node:http proxy | hyper/axum reverse proxy |
| node:child_process `execFile` for git/sh, `chown`, `kill` | `tokio::process::Command` with `std::os::unix::process::CommandExt::{uid,gid}`; file chown via `nix`/`std::os::unix::fs::chown` |
| zod schemas incl. `z.toJSONSchema(module.resultSchema)` | serde + `schemars` for pack `resultSchema` (module result types live in other areas: intake, brief, build, review, verify) |
| bun `setInterval`/timers; Next route `app/mcp/route.ts` (HTTP MCP: `callTool`, `AGENT_INSTRUCTIONS`) | axum handler speaking MCP (JSON-RPC over streamable HTTP: `initialize` with `instructions`, `tools/list`, `tools/call`); keys: agent key vs personal key (auth area) |
| `pack/` dir read from disk (skills, pack.yaml) | keep, `serde_yaml` |
| scripts (`bun run jobs`, `jobs:poll`) and compose `worker`/`poller` | single binary subcommands (`serve`, `worker`); poller disappears; startup orphan cleanup not needed without `payload_jobs` |
Other-area callers/callees: `submit.ts` (submit, failRun, releaseRun, expireRuns, parkOnNeed, advance), `engine.ts` (enqueue, releaseLive, advance, AdvanceDeps), `decide.ts` (releaseLive; mcp decide), `stop.ts`, `mirror/react-run.ts`, `forge/writer` (openPullRequest, mergePullRequest), `forge/reader`, `forge/limits` (`holdForRecordError`), `requests/handover` (`handOver`, `unseenComments`, `markDelivered`), `conversations/store`, `mirror/search`, `lib/knowledge`, `memory(-documents)`, `views/*` (rows, sql, attachments), `attachments/store` (`requestUpload`), `cost-store` (measureRuns), `lib/gateway*` (tiers, health, usage), `lib/connection` + `lib/adapters` (git tokens), UI (`runs/[id]/page.tsx`, StageAside, StepRow use Run/steps types), `lean.ts` (MODULES, skillFor, tierFor), `modules/build/module.ts`.

## 7. Reduce candidates

| Item | Evidence | Conf. |
|---|---|---|
| Payload job glue: `syncJobEnums`, `reclaimStaleJobs`, `reclaimJobs` task, `reclaim-orphans.ts`, `STALE_JOB_MS`, `run-agent` TaskConfig + `runOnce` (queue-a-job-to-run-one-job), `poller` service | exist only because of the Payload queue; none needed with tokio tasks | high |
| `StepRecord`, `ToolCallRecord`, `AgentState.toolCalls/steps/results`, PostToolUse/Failure recording, `recordStep`, `types.ts` | written in hooks.ts/agent.ts; only read in units.test.ts (dedupe check); `execute` returns only `costUsd` | high |
| `mergeBase` (clone.ts) | callers only packages/runner/test/clone.test.ts and README; no app caller | high |
| `execute` options `product`, `ticket`, `instructions` | `deps.ts` never passes them (`instructions` always `''`); gateway template reads `x-bauherr-product/ticket` so product/ticket are an unfinished feature, not dead: decide to wire or drop | medium |
| `RunnerDeps.beatMs`, `agent`, `model`, `access` indirection | needed only for test doubles; fine as trait but single impl | low |
| `READ_ONLY` includes `'done'`; `claim` guard `r.stage <> 'done'` and test "run left over from the removed Learn step" | legacy of removed Learn step (migration 20261119 drop_legacy_engine) | medium (drop if import has no such rows) |
| `claim.executor` optional (null = any) | only callers pass `'session'`/`'runner'`; tests call without it (parked-need, closed-runs) | medium |
| Tier duplication: `deps.ts TIERS` (role->tier) vs `pack/pack.yaml roles.*.tier` (`tierIn`) | two sources of role->tier; pack tier only informs session subagents | medium |
| `ClientSessionMissing` check after schema | `clientSession` is optional in zod but mandatory at runtime; make required in the schema | low |
| `mcp/decide.ts` inside run/mcp | person tool, not run-related; belongs with decide | low |
| `hashOf`, `IDLE_PAUSE_MINUTES`, `Contexts`/`Access` exports | exported, used in-file/tests only | low |
| `release` vs `releaseLive` vs `finishRun` three near-identical status UPDATEs; `markRefused` duplicates `submit.refuse` | | low |
| `keepAlive` heartbeat swallows all errors, never reports lost lease | not dead, but heartbeat after lease loss silently continues the agent | (bug, see 9) |
| `ask.ts` regex linting (4 regex families) | speculative heuristics but pinned by tests (mcp-run-tools, question fixtures); keep, but isolate in one module | low |
| `planProgress` | UI-only logic in core/run/steps.ts; move to SPA | medium |

## 8. Tests that pin this area (port must keep)

Server (`apps/server/tests`):
- `core/leases.test.ts`: enqueue idempotent for same stage+fingerprint; refuses second live run with other fingerprint; new run after release; claim null when empty; order rank then oldest; lease set, only hash stored; concurrent claims never share a run; heartbeat extends lease + appends step; keeps newest 50; wrong token distinct error, run untouched; unclaimed run refused; expire only lapsed claimed; executor split session vs runner; session with several runs expires only the silent one; run of removed Learn step never claimed.
- `core/closed-runs.test.ts`: ticket close releases queued/claimed run once, late submit refused with distinct error; released live run at done; claim ignores closed record before engine release; submit on closed record changes nothing.
- `core/concurrency.test.ts`: exactly one of two concurrent submits/decisions wins; stale seq refused.
- `core/expire-task.test.ts`: scheduled job releases lapsed run.
- `core/mcp-tools.test.ts`, `mcp-route.test.ts`, `mcp-run-tools.test.ts`, `mcp-instructions.test.ts`, `cost-measure.test.ts` (link part), `attach-tool.test.ts`: ten tools, short descriptions, unknown fields refused, key kinds, session refresh per key+role+instance, capacity clamp 1..4 + at_capacity with held ids, ModuleMissing keeps run queued, workspace isolation (`RunNotFound`), lease token of one run cannot act on another, clientSession required + regex, instructions wording (idle poll, stop only when owner says, >=1 minute pause), attach_proof forms/limits, ask opens question and hands answer to next run, release with `need` parks.
- `core/context-pack.test.ts`, `context-parts.test.ts`, `run-source.test.ts`, `comments-to-agent.test.ts`: skill + intake facts, similar (<=3, brief only, outcome/reason), AGENTS.md cut flag, handoff hidden for verifier/reviewer, source limits (8000/2000/30, factory flag, older count, adopted PR, unmirrored issue -> null), comment delivered exactly once between heartbeats, delivered on the locked tx, hostile text kept in reference fields, tier from pack.yaml, fetch_file.
- `core/runner-job.test.ts`, `runner-access.test.ts`, `runner-forge-outage.test.ts`, `runner-pool.test.ts`, `runner-proofs.test.ts` (+ `runner-harness.ts`): PR opened and `pr/headSha/patchId` filled from checkout; `.bauherr` never committed and removed at end; context files written; no change -> failed with reason; fix turn once, second invalid -> failed, missing result file -> failed; agent failure matrix; heartbeat extends lease and notes steps; lost lease pushes nothing; session products untouched by Runner and vice versa; whole flow intake->verify on fake forge; send-back Build pushes to same PR; moved branch -> "branch moved"; GitHub App installation token fresh for upload, token absent from stored errors; PAT and GitLab (`oauth2`) access; forge down -> released, not failed, other errors fail; pool never exceeds limit, waits on stop, survives a throwing run; proofs: command exit code + output stored, non-zero exit blocks "met", text/link proofs, unknown criterion/offline command/duplicate ref refused with one fix turn, env allowlist, "changes with nothing to fix" gets extra turn not Build.
- `run-steps.test.ts`: step schema forms, 4 KB output tail, strict fields, legacy steps, criteria map, planProgress; skills name step fields.
- `stale-jobs.test.ts`, `task-slug-migration.test.ts`, `migrations-registry.test.ts`: Payload-job only (reclaim, health staleness gap follows schedule); keep the health-staleness behaviour, drop the rest.
- `core/parked-need.test.ts`, `merge-wiring.test.ts`, `lifecycle-config.test.ts`: `lifecycleConfig`/`mergeVia` outputs.
Package (`packages/runner/test`, bun): `clone.test.ts` (token not in config/env, auth header per network call, user default vs oauth2, planted config/hooks inert, push to same branch, conflict state of mergeBase), `workdir.test.ts` (`.bauherr` never committed, patchId needs fetched base, `useToken` swaps credential without disk write), `proxy.test.ts` (key + run headers injected, client auth dropped, streaming; 429 budget fires once and later requests answered locally), `units.test.ts` (write-scope incl. symlink escape and owned paths, egress guard, agent env has no gateway key / cloud creds for every provider preset, read-only agent has no shell and no Edit, spin on 3rd identical failing command, another tool resets), `execute.test.ts` (cost reported, budget stop and timeout become failures; run against the real SDK binary and a stub gateway), `isolation.test.ts` (root-only: per-run uid, allowlist env, ownership, two runs cannot read each other, leftover processes killed; non-root: no identity; agent-written files read without following symlinks and capped; Dockerfile creates run users).
No e2e directory references this area.

## 9. Gotchas and open questions

### 9.1 What a claude-CLI-headless driver must provide (replaces SDK)
Needed behaviours, mapped to CLI (verify flags with `claude --help` of the pinned version; SDK 0.3.312 bundles the binary the tests run):
- `claude -p <prompt> --output-format stream-json --verbose --model <m> --max-turns 80 --max-budget-usd 5 --permission-mode dontAsk --tools <list> --allowedTools <list> --disallowedTools <list> --strict-mcp-config --append-system-prompt <text> --no-session-persistence`, and an empty setting-sources equivalent (no user/project settings, no CLAUDE.md).
- Env = exact allowlist (3.9) via `env_clear()`, `ANTHROPIC_BASE_URL` = proxy, dummy `ANTHROPIC_API_KEY`; `cwd` = checkout; uid/gid drop in `pre_exec`/`Command::uid`.
- Result: parse the final stream-json `result` event: `subtype`, `is_error`, `result`, `total_cost_usd`.
- Guards: SDK callback hooks do not exist in the CLI. Options: (a) pass `--settings <json>` with command hooks `PreToolUse` (matchers `Edit|Write`, `Bash|WebFetch|WebSearch`) that call the same Rust binary (`bauherr guard write|egress`) reading the hook JSON on stdin and printing `hookSpecificOutput.permissionDecision`; cwd/owned paths/gateway host passed via env/args; (b) keep the logic in the parent by denying via permission rules only. Port `writeScopeGuard`/`egressGuard` as pure Rust fns shared by both.
- Spin detection: do it in the parent from the stream (`tool_use` Bash input + matching `tool_result` content/`is_error`, exit code from "Exit code N") instead of PostToolUse hooks; on spin or timeout or proxy-budget kill the child (process group) and set the same failure reasons.
- Timeout 25 min, abort -> kill child + `kill -KILL -1` as run uid; close proxy.
- Streaming steps are NOT needed (records unused); a heartbeat timer is independent of the stream.
- Cost: `total_cost_usd` from `result`; if absent (stream cut) cost is 0 for that turn; gateway-based `measure-cost` is the authoritative number later (check `cost-store`, `cost_source`).

### 9.2 Gotchas
- A PreToolUse hook answering `allow` may bypass `allowedTools`/`dontAsk` for that call (docs: hooks allow skips the permission prompt; deny rules still win). The Bash allowlist (`git status/diff/add/commit`, `npm test/run`) may therefore be moot: any Bash command passing `egressGuard` and not in `disallowedTools` would run. Unverified; the test only asserts the read-only agent has no shell. Decide explicitly in Rust: make the hook return `deny` or no decision (let permission rules decide) for non-matching commands, and test it against the real CLI.
- `egressGuard` is a regex over the command string (bypassable: `python -c`, `node -e`, `npm run <script>`); real isolation is network policy of the worker container, not the guard. Proof commands run with `sh -c` and the same weak regex.
- Fix turn after proofs: earlier proof rows are not removed (duplicates, 3.6b).
- `heartbeat`/`authorize` ignore `lease_expires_at`: a lapsed-but-not-yet-expired run can still submit; only `plan.holdLease` checks expiry (before push and before opening the PR). `keepAlive` ignores heartbeat failures, so a run that lost its lease keeps burning budget until the next `addCost`/seal; consider cancelling the agent on `RunNotClaimed`.
- Shutdown (`SIGTERM`) waits for all in-flight runs (up to 25 min per turn, more with fix/comment turns); container stop timeout kills it first; the run then lapses via lease expiry. Port should abort children and `release`/leave to expiry deliberately.
- Worker `leased_by` is `runner-<role>` for every process: no per-process ownership, no way to release a dead worker's runs early (30 min wait). Consider `runner-<hostname>-<pid>` and release on startup.
- `claim()` sets `model` only from `agent_sessions` (NULL for runner); runner model is chosen later and never stored on the run.
- `engineDeps().now` is a snapshot: always call `deps.engine()` freshly (code does); Rust: pass a clock.
- `enqueue` conflict path: if the live run ends between INSERT and SELECT the error is `RecordNotFound` (misleading); do it in one tx or retry.
- `expire` and its `run.expired` event are two statements, not atomic; an expired run without event is possible on crash; make it one tx in Rust.
- next_work: claim tx commits before `contextPack`; if pack building fails with anything but `ModuleMissing` the run stays claimed until expiry (session may retry `next_work` and sees it as held).
- `result.json` that is not an object becomes `{}`; runner facts then override; submit refuses -> normal fix turn.
- JSON Schema for `resultSchema` must keep zod semantics (`io:'input'`), including `pr/headSha/patchId` removal for the file the agent sees.
- Comment ordering/limits and `DISCLOSURE` prefix detection must match exactly (factory comments flagged).
- Time: cron strings are 6-field with seconds; `0 7 * * * *` is minute 7 hourly (not 07:00 daily).
- Memory selection and similar tickets are frozen per run in `stage_runs.context`; a retry run (new row) re-selects.

### 9.3 Open questions for the designer
1. Single binary with `serve` + `worker` subcommands, or keep a separate worker process (needed: worker runs as root with SETUID/SETGID caps; server should not)?
2. Keep the 32-uid identity pool (needs root worker) or switch to per-run containers/bwrap/namespaces? The CLI still needs an unprivileged identity.
3. Wire `x-bauherr-product` / `x-bauherr-ticket` (gateway template expects them, `execute` never receives them) or drop from proxy and template?
4. Cost source of truth: SDK `total_cost_usd` via `addCost` vs gateway measurement in `cost-store` (both write `stage_runs.cost_usd`); pick one for Runner runs.
5. Keep `Executor` split per product (`products.executor`) and both executors, or reduce to the Runner only? MCP sessions (10 tools, capacity, instances) are the larger surface.
6. Remove the `done`-stage/Learn leftovers (3.4, 7) in the fresh schema and import? Check live data for `stage_runs` rows with stage `done`/unknown stages.
7. Scheduler cluster semantics: one worker only (in-process mutex) or several (advisory locks)? Today Payload locks via DB.
8. `ask` linting heuristics: keep as regex (needs `fancy-regex` for lookahead) or simplify?
9. Which module result types/JSON schemas live where, since `contextPack.resultSchema` needs them at claim time (areas: modules/intake, brief, build, review, verify)?
10. Does the new MCP endpoint need to support the pinned wording `AGENT_INSTRUCTIONS`, or is the Runner the only executor going forward?
