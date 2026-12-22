# Spec: apps/server/src/core/views (read models)

## 1. Purpose, inventory

Read-only projections of records/events/runs/mirror into the shapes the UI renders (board, inbox, ticket page, run page, request portal, insights, settings, holds). No writes, no forge/LLM/network calls; Postgres only (raw SQL via drizzle `payload.db.drizzle.execute(sql...)`; zod parses every row). Port = one axum JSON endpoint (or library fn) per exported view; SQL ports nearly verbatim to sqlx.

Whole dir: 46 files, 4503 lines. All read in full.

| file | lines | role |
|---|---|---|
| sql.ts | 67 | shared SQL fragments + constants (STAGE_ENTRY, TERMINAL_EVENTS, AGENT_SILENCE_MS, scope, noSessionSql, planStepSql, silentSql) |
| rows.ts | 244 | THE core query `rowsSql` -> `TicketRow`; closedAsOf/endedOf |
| board.ts | 220 | `board`, `laneMore`, `toCard`, `heldOf`, `relationCounts`, `BoardCard` |
| lanes.ts | 50 | lane windowing (row_number per lane), keyset continue, lane totals |
| inbox.ts | 99 | 4-group inbox (you/working/others/done) with keyset paging |
| ticket.ts | 327 | `ticket()` full ticket page (`TicketView`) |
| ticket-parts.ts | 205 | runs, proofs, mirror item, checks, other pulls loaders |
| ticket-relations.ts | 143 | relation groups for one ticket, ticket search, item<->record lookups |
| relations.ts | 164 | relation graph -> per-card `CardRelations` |
| status.ts | 98 | `TicketStatus` rule table, `TicketState`, stuck reasons |
| card-meta.ts | 45 | progress, silent minutes, back-move detection |
| classified.ts | 7 | wrapper over `intake/candidates.classify` |
| run.ts | 142 | `runPage` |
| run-health.ts | 64 | run health word/sentence |
| run-feed.ts | 111 | merge runs + events + steers into stage feed |
| activity.ts | 54 | event list with labels, comment folding |
| labels.ts | 110 | event-type -> sentence table |
| timeline.ts | 82 | event-type -> mark {kind,tone,state,enters} |
| failures.ts | 53 | failed-run list + forge error prettifier |
| positions.ts | 33 | verify-rounds card positions (capped texts) |
| decision.ts | 48 | decision card options/recommendation |
| steering.ts | 22 | owner steer comments + readAt |
| attachments.ts | 79 | mockup/run attachment lists, `readImage` |
| request-story.ts | 224 | request portal story (`RequestStory`) |
| request-status.ts | 78 | portal status word/tone/mark/bucket, `listRequests` |
| request-list.ts | 59 | portal paging + bucket counts (SQL) |
| request-access.ts | 26 | record -> scope, `mayOpenRequest` (authz) |
| stats.ts | 100 | per-stage counts/median/live runs |
| stays.ts | 30 | per-stage median stay (SQL window) |
| totals.ts | 70 | header totals (7/30 day) |
| insights.ts | 79 | `summarize` time summary |
| insights-page.ts | 72 | `insightsPage` assembly |
| time-load.ts | 152 | load done tickets/events/runs -> `TicketData` |
| time-split.ts | 136 | event-fold time accounting (agent/you/ci/queued) |
| cost-view.ts | 80 | cost summary per stage-role, per ticket, top 3 |
| model-cost-view.ts | 151 | per-model cost from `run_model_cost` |
| holds.ts | 112 | "holding up work" strip |
| owner.ts | 15 | count waiting on owner |
| capacity.ts | 31 | live session capacity |
| sessions.ts | 79 | agent session list per owner |
| someday.ts | 49 | count of someday-labelled held issues |
| first-look.ts | 158 | connect-wizard "first look" counts |
| product-settings.ts | 168 | product settings read + forge check names |
| instruction-files.ts | 46 | repo instruction files with reach/warnings |
| memory-products.ts | 23 | product list for memory page |
| refs.ts | 72 | `#N`/`!N` mention resolution map |
| reorder.ts | 26 | pure rank computation for drag-reorder |

## 2. Public surface

Conventions: `payload` arg = DB handle (replace by `&PgPool`). `RowFilter = {workspace, product?, now, history?: 'week'|'all', ids?, without?}`; `now` is a parameter everywhere (testable clock): keep. Timestamps leave as ISO strings (board/ticket) or Date (TicketRow, internal). bigint/numeric come through `z.coerce.number()` (Rust: i64/f64).

### 2.1 Board family (board.ts, lanes.ts, rows.ts, relations.ts, card-meta.ts, status.ts)

| fn | signature | behaviour |
|---|---|---|
| `loadRows` | `(filter) -> TicketRow[]` | `SELECT q.* FROM (rowsSql) q ORDER BY "rank","entered_at","id"` (ROW_ORDER) |
| `rowsSql` | `(filter) -> sql` | one row per record; columns in 4.1, window rule in 3.1 |
| `closedAsOf(type, reason)` | -> ClosedAs or null | `brief.discarded` -> 'discarded'; else reason if in [answered, not-a-bug, duplicate, not-planned, discarded, closed-on-forge, archived] |
| `endedOf(type)` | -> 'accepted' / 'closed' / null | null if no terminal; ACCEPTED = [result.accepted, production.approved, ticket.done-elsewhere] -> accepted; else closed |
| `board` | `(filter, limit?, scope:{relation?:'blocking'|'blocked', parent?:'with'|'without'}) -> Board` | `Board={stages: Record<Stage,BoardCard[]>, held: HeldItem[], parked: BoardCard[], totals: Record<Stage,number>|null}`. Loads relations (all edges of workspace), narrows filter via `scoped()`, rows = `limit===undefined ? loadRows : loadLanes(limit)`. `held` only when unscoped; `totals` only when scoped AND limit given. Parked rows -> `parked`; others -> stages[row.stage], except stage 'done' only if terminal_at within 7 days. Every card gets `relations` from the map (null if none) |
| `laneMore` | `(filter, {stage, after: LaneCursor, limit, scope?}) -> BoardCard[]` | keyset continue of one lane |
| `laneCursor(card)` | -> `{rank, enteredAt, id: recordId}` | |
| `relationCounts` | `(filter) -> {blocking, blocked}` | count of LIVE records with blocks / blockedBy relations |
| `toCard(row)` | `TicketRow -> BoardCard` | pure; 3.3, 3.4 |
| `heldOf` | `(filter) -> HeldItem[]` | `classify(...)` filtered `selection.action==='hold'` -> `{itemId,repo,number,title,url,author,reason}` (HeldItem type in intake/held) |
| `loadLanes` | `(filter, limit)` | `row_number() OVER (PARTITION BY lane, parked IS NOT NULL ORDER BY ROW_ORDER)`; keep all parked or `rn<=limit`; done lane only `terminal_at >= now-7d` |
| `loadLaneAfter` | `(filter,{stage,after,limit})` | `parked IS NULL AND lane=stage AND (rank,entered_at,id) > cursor` ORDER BY ROW_ORDER LIMIT |
| `loadLaneTotals` | `(filter) -> Record<Stage,number>` | count per lane, non-parked, done only if terminal_at >= now-7d |
| `loadRelations` | `(workspace) -> Map<recordId, CardRelations>` | edges `ticket_relations` type IN ('blocks','part-of') joined to mirror_items + records; graph built in memory |
| `relationsByRecord` | `(edges, items) -> Map` | pure graph fn |

`BoardCard` JSON: `{recordId, number, repo, title, product:{id,name}, stage, waitingOn, state, status, detail:string|null, enteredAt:iso, run:{role,leasedBy}|null, rank, cardKind:'brief'|'result'|'question'|null, cardReason|null, parkedReason|null, closedAs|null, criteria:{met,total}|null (null when total 0), adopted:{pr,author}|null, noSession:{role,since}|null, progress:{step,of}|null, silentMinutes|null, backFrom:{stage,at}|null, relations:CardRelations|null}`.
`CardRelations = {blocks:RelatedTicket[], blockedBy:RelatedTicket[], parent:(RelatedTicket&{parts:Parts})|null, parts:Parts|null}`; `RelatedTicket={number,title,stage:string(word),recordId|null}`; `Parts={done,total,tickets}`.

### 2.2 Inbox (inbox.ts)
- `loadInbox(filter, firstSizes: Record<'you'|'working'|'others'|'done', number>) -> Record<group, InboxChunk>`; `InboxChunk={cards:BoardCard[], total, cursor:{updatedAt,id,blocked}|null}`. One key query (window `row_number()`/`count()` per group), then `loadRows({...filter, ids})` + `toCard`. Group CASE, first match: not LIVE -> 'done'; parked -> 'others'; STUCK or waiting_on='owner' -> 'you'; waiting_on='agents' AND noSession -> 'you'; waiting_on='agents' AND live run -> 'working'; else 'others'. `blocked` = live, not parked, not stuck, waiting_on agents, noSession (sorted after unblocked). Sort per group: `blocked, at DESC, id DESC`, `at = date_trunc('milliseconds', r.updated_at)`. Done group = terminal event within 7d, not 'archived', and `updated_at` within 7d.
- `inboxMore(filter,{group,after,limit}) -> InboxChunk`, keyset: `blocked > c.blocked OR (blocked = c.blocked AND (at,id) < (c.updatedAt,c.id))`; total 0.

### 2.3 Ticket page (ticket.ts, ticket-parts.ts)
`ticket({workspace, recordId}) -> TicketView`. Throws `RecordNotFound("Record N does not exist: check the id.")` if record missing or in other workspace (same message). Fields:

`recordId, number, title (mirror title or "#N"), status, noSession (only if status==='waiting-for-session'), closedAs, ended, facts (IntakeFacts only when stage==='intake', loadIntakeFacts), version, stage ('done' if ended), waitingOn, parked, card, decision (DecisionView|null), acceptedUnmet:string[], record:TicketRecord (full JSON), fromReadiness:number|null (productOfRecord iff record.source.readiness defined), checksNotStarted (first of loadNotStarted), source:{repo,number,title,body,url}|null, events:EventView[] (activityOf), runs:RunView[], failures, proofs:ProofGroup[], mockups:AttachmentView[], refinement (refinementOf(events), in refine/view), commentFiles, comments:RequestComment[], steering:SteerView[], noMockup, pairs:(Pair&{mockup})[], pullRequest:PullView|null, verifySince, similarItems:ItemHit[] (similarItems(issue.id, 3, 'issue')), adopted, otherPulls, deploy:DeployView|null, staging:StagingView|null, deployUnconfirmed, positions, canGoBack, canArchive, archived, restorable, timing:{time:TicketTime, cost:TicketCost}`.

Rules:
- `endOf`: if waitingOn!=='nobody' or parked!==null -> ended null. Else last TERMINAL event; `ended = endedOf(type) ?? 'closed'`; closedAs only when closed (reason = event.data.reason if present).
- `statusFor`: live run = first run with status queued|claimed; claimed = live.status==='claimed'; reviewer = live.role==='reviewer'; `questionDrafted = questionPostedAt(events) === null` (true when no question posted yet).
- `noSessionOf`: oldest queued run (ORDER BY s.id LIMIT 1) where `noSessionSql(new Date())` -> `{role, since}`.
- `pullsOf`: pr = `source.adopted.pr ?? last build.submitted.data.pr`; `PullView={number,title,url,state,headSha,author,checks:CheckView[]}`; checks = mirror_checks where item_id and `sha = item.headSha` ORDER BY name. `adopted.author = pullRequest.author ?? ''`. `otherPulls`: open, not gone PRs in same repo with `closes @> [issueNumber]`, number<>pr, `state: 'draft'|'open'`.
- `deployOf`: only if `card.reason==='deploy-stalled'`, last `ship.deploy-stalled` and `ship.merged` exist and pull present: `{reason:'failed'|'overdue', checks, url: commitChecksUrl(forge, pull.url, merged.sha)}`.
- `stagingOf`: needs `ship.merged`, later `ship.deployed`, and pull. mirror_checks for (item id, merged sha) with names STAGING_DEPLOYMENT and STAGING_VERSION (consts in `../deploy`) both `conclusion==='success'` else `{staging:null, deployUnconfirmed:true}`; else `{staging:{since: deployed.createdAt, sha, url (only if ^https?://)}, deployUnconfirmed:false}`. No merge/deploy -> null/false.
- `verifySince` = createdAt of last event with `STAGE_ENTRY[type]==='verify'`.
- `noMockup` = record.visible && mockups.length===0. `pairs` = [] unless record.visible; `pairsOf(screens, loadShots)` then attach matching mockup by `screen`.
- archive: canGoBack/canArchive from `lifecycle`; `archived = folded.closed==='archived'`; `restorable = archived || (closed==='closed-on-forge' && !closedByAdoptedPull)`; closedByAdoptedPull = adopted pull's mirror item state==='closed'.
- `timing`: `loadTickets([id])` -> `{time, cost: costOf(runs)}`; RecordNotFound if absent.
- Exported helpers: `loadRuns` (RunView incl. steps, criteriaChecks default {}, context, beatAt=updated_at), `loadProofs` (grouped by criterion, ORDER BY criterion,id; attachment only if `attachments.content IS NOT NULL`), `loadItem`, `loadChecks`, `loadOtherPulls`, `pullNumberOf`, `closedByAdoptedPull` (also used by core/archive.ts). `MirrorItem` defaults: body/url/headSha/author null -> ''.

### 2.4 Run page (run.ts, run-health.ts, run-feed.ts)
- `runPage({workspace, runId, withCost, now?}) -> RunPage`; throws `RunNotFound("Run N does not exist: check the id.")` (filter `stage_runs.workspace_id`). Fields: `id, stage, role, status, leasedBy, steps, error, startedAt (= started_at ?? created_at), finishedAt, ticket:{recordId,repo,number,title}, handoff, parts:RunPart[], costUsd (null unless withCost), attachments:AttachmentView[], health:RunHealth, pullRequest:{number,url,forge}|null` (null unless mirror item has a url).
- `handoff`: record.handoff only when run.stage==='build', status in [submitted, failed, expired], handoff != ''.
- `parts` (labels exact): `Stage skill`=stage; `Record`=`goal, N criterion|criteria, N decision|decisions`; `Result schema`=stage; if stage==='intake': `Intake facts`='the issue, its comments, similar issues'; then if context.agentsFile.given: `Repository map` = 'AGENTS.md' or 'AGENTS.md, cut'; if context.memory non-empty: `Memory` = scopes joined ', '; if context.similar non-empty: `Similar tickets` = count.
- `runHealth(run, sessionConnected, now) -> {word, sentence, action}`: queued: session ? `Working` "Queued. A {role} session is connected and takes it next." : `Waiting for a session` "No {role} session is connected. This run starts when one claims it." action 'connect'. claimed: silent = now-updated_at >= 10 min -> `Stuck` "No sign of life for N min. The agent may have stopped."; else `Working` "Working. Last sign of life N min ago." submitted -> `Finished` "The run finished and handed its result on." failed/expired -> `Failed` "The run failed|expired{: error | .}" action 'ticket'; default (released) -> `Failed` "The run was released before it finished{: error | .}" action 'ticket'. Session check only for queued: agent_sessions same workspace+role, `disconnected_at IS NULL`, `last_seen_at >= now-10min`. N = floor(minutes), min 0.
- `runFeed({runs, events, steering}) -> FeedItem[]` pure: FeedRun {type:'run', id, stage, role, status, round (ordinal among same stage+role), startedAt, endedAt, beatAt, error, steps} + FeedEvent {type:'event', id, stage (stage current when event happened, starting 'intake', advanced by `enters`), at, text=label}. Steps = reported steps (kindOf from run/steps; status default `status ?? (last && run claimed ? 'running' : 'done')`) + steers with `startedAt <= at <= finishedAt` (open end if unfinished), sorted by `at` (string compare). Overall sort by `startedAt ?? beatAt` / event.at (string compare). Event filter: not request.commented / run.comments.delivered, not `forge.write.*`, and (kind in owner|factory|criteria OR enters!==null). `isLive(run)` = status in queued|claimed. `feedOfStage(feed, stage)`.

### 2.5 Portal (request-*.ts)
- `requestStatus(row, mine) -> {word,tone,mark,bucket}`: ended 'accepted' -> `Live`/ok/'✓'/live; ended 'closed' -> `Closed[: reason]`/neutral/'×'/closed (reason words: not-a-bug 'not a bug', duplicate, not-planned 'not planned', discarded, closed-on-forge 'closed in the issue tracker', archived, answered). Else statusOf with noSession=false: (queued && stage intake) -> `Received`; reporter-asked -> mine ? `Waiting for you` : `Waiting for the requester` (warn, '!'); brief-needs-approval -> `Plan waiting for approval` (neutral, '·'); result-ready -> `Ready to try` (ok, '✓'); triaging | question-drafted -> `Received` (neutral, '·'); else `In progress` (accent, '◐'). All open ones bucket 'open'. Tones: neutral|accent|ok|warn.
- `listRequests(rows, viewer:{forgeLogins, sentRecordIds}) -> {row,status,mine}[]` sorted by changedAt desc; mine = `reporter.toLowerCase()` in forgeLogins OR recordId in sentRecordIds.
- `requestPage(filter,{viewer, show:'open'|'live'|'closed'|'mine', after:{changedAt,id}|null, limit}) -> {rows, cursor}` ORDER BY changed_at DESC, id DESC; keyset `(changed_at,id) < cursor`; cursor non-null iff rows.length===limit. BUCKET SQL: LIVE -> 'open'; terminal_type IN accepted set -> 'live'; else 'closed'. `requestCounts -> {open,live,closed,mine}` (mine = sum of per-bucket mine counts; mine SQL = `lower(reporter) IN logins OR id IN sentIds`, empty list -> false).
- `requestStory({workspace,recordId}) -> RequestStory={recordId, number, title, status, ended, live:LiveVersion|null, events:StoryEvent[], about:{type,by,created,product}, links:{issue,staging}}` = `ticket()` + extra queries. StoryEvent `{id, kind: sent|plan|approved|comment|ready|live|closed, at, who, title, text, images[{id,caption}], files[{name,url,image}], lists[{heading,items}], seen}`. Assembly: `sent` (at = first event createdAt, who = `reporter` or `reporter (Bauherr|Product owner)`, title 'Request sent', text = ticket title); per brief.submitted a `plan` (title 'The plan' for v1 else 'Plan updated', who 'Factory'; only latest carries `text=goal` and lists 'What will be checked' (criteria texts) and 'Not part of it' (outOfScope, if any); images = that run's mockups with `!html`); `approved` ('Plan approved', who 'Bauherr' if data.by==='owner' else 'Factory'); per verify.passed a `ready` ('Ready to try'; latest only: images `Before: {screen}, {width} px` / `After: ...`, list 'What was checked' items `✓ text` or `– text`); close events (`kind:'closed'`, who 'Factory'): result.accepted 'Closed: accepted', brief.discarded 'Closed: the plan was discarded', ticket.done-elsewhere 'Closed: the work was already done', ticket.closed 'Closed', intake.closed 'Closed: not taken on'; forge `mirror_comments` (skip bodies starting with DISCLOSURE after trimStart; id `comment-{at}-{author}`, title 'Comment'); request comments (id `request-comment-{id}`, `seen` = createdAt of first `run.comments.delivered` with `data.through >= comment.id`, files url via commentFileUrl, `image` = contentType starts 'image/'); `live` (`Live in {version}`, file `Notes of {version}` if notes). Sorted by Date.parse(at). `about.type` words: bug 'Problem', question 'Question', change 'Change', chore 'Upkeep'. `links.staging = products.staging_url`.
- `requestScope(recordId) -> {workspace, product|null}|null`; `mayOpenRequest(person, scope)`: product-owner -> requires assignment for workspace; `assignment.scope==='workspace'` or product in assignment.products; bauherr -> `mayWorkIn(person, workspace)`; else false (`lib/people`, outside scope).

### 2.6 Insights / cost / time (insights*.ts, time-*.ts, cost-view.ts, model-cost-view.ts, stats.ts, stays.ts, totals.ts)
- `insightsPage({workspace, product?, days: 7|30|90, now}) -> InsightsView={days, product|null, products:{id,name}[] (ORDER BY name,id), time:TimeSummary, cost:CostSummary, outside:number|null, models:ModelCostView, autoAccepted:{total,sentBack}, totals:Totals}`. product ignored if not in workspace. `outside` = sum of `outsideCost(workspace).days[day]` for `day >= (now-days).toISOString().slice(0,10)`; null if never stored (`../cost-store`).
- `doneTickets({workspace, product?, now, days}) -> TicketData[]`: records with event result.accepted | ticket.done-elsewhere created >= now-days; `loadTickets`; keep `time.doneAt !== null && doneAt >= since`.
- `loadTickets(ids, now) -> TicketData[]` (3 queries: records+issue title, events ORDER BY id parsed with `parseEvent`, runs). `TicketData={recordId, productId, number, title, time, runs:RunCost[]}`; `RunCost={id, stage, role, status, costUsd, costSource, inputTokens, outputTokens, seconds, claimed, createdAt}`: `costUsd` = cost_usd ONLY when `cost_source==='gateway'` else null; `seconds` = finished-started or 0; `claimed = started_at !== null`.
- `timeOf` / `summarize` / `summarizeCost` / `costOf` / `modelCostView`: 3.6, 3.7.
- `stageStats(filter) -> {stages:StageStat[6 in STAGES order], totals}`; 4 parallel queries (test pins 4). `StageStat={stage, counts:{owner,agents,stuck,others}, total, medianSeconds|null, runs:[{recordId,number,role,leasedBy,status}]}`. counts: non-parked records with waiting_on<>'nobody', grouped by (stage, waiting_on, stuck, has_run), mapped via `stateOf`, 'none' dropped. total: stage 'done' -> `totals.finishedLast7Days`; else sum of 4 states. Medians window 30 days. runs = live runs ORDER BY s.id.
- `loadTotals(filter) -> Totals`: 4.3. `loadMedians(filter, since) -> Map<Stage, seconds>`: stays from `STAGE_ENTRY` events + synthetic intake at created_at, `lead()` windows, stay counted if it ended >= since, stage<>'done', `percentile_cont(0.5)`.

### 2.7 Holds, owner, capacity, sessions, someday
- `holds({workspace, now}) -> Hold[]` order: observing, unattended (session holds then runner-idle), stuck, failedSyncs, checks-not-started. Hold union: `{kind:'product-observing', product, name, waiting}`, `{kind:'no-agent-connected', role, queued, byStage:[{stage,queued}]}`, `{kind:'runner-idle', queued}`, `{kind:'tickets-stuck', tickets:[{recordId,repo,number}]}`, `{kind:'sync-failed', repo, error, at}`, `{kind:'checks-not-started', recordId, number, waitedMinutes}` (from `readiness/not-started.loadNotStarted`).
  - observing: products with `state='observing'` and >=1 LIVE record: waiting = count.
  - queuedRows: queued runs grouped (stage, role, coalesce(executor,'session')); `stale` = created before now-10min; `silent` = no live agent_session of that role seen in 10 min. Session products hold when silent (one hold per role, byStage); runner products hold `runner-idle` with sum of stale.
  - stuck = loadRows(filter) with parked null and isStuck(card). failedSyncs: ticket_sources with `last_error IS NOT NULL` ORDER BY id.
- `noAgentConnected(filter)`: session holds only.
- `waitingOnOwner(workspace) -> number`: LIVE non-parked records with waiting_on='owner' OR STUCK OR (waiting_on='agents' AND noSession).
- `capacityOf(workspace, now) -> {builders, reviewers, slots (sum capacity), busy (claimed runs with lease_expires_at > now, leased_by = a.public_id)}` over sessions with `disconnected_at IS NULL AND last_seen_at >= now-2min`.
- `agentSessions({workspace, owner, now}) -> SessionRow[]` (id, role, label, keyLabel (agent_keys.label or ''), connectedAt, lastSeenAt, state, capacity, tickets[{recordId,number}]) LIMIT 20 ORDER BY connected_at DESC, id DESC; state: closed (disconnected_at set) > working (has claimed unexpired runs) > idle (last_seen within 2 min) > silent.
- `somedayCounts({workspace, product?}) -> [{product, forge, repo, config, count}]`: open, not-gone issues labelled `bauherr:someday` with no record, where product `intake_excluded_labels` also contains it; grouped by product, kind, repo, connection config; ORDER BY product id, repo.

### 2.8 Settings / connect / misc
- `productSettings({workspace, product}) -> ProductSettings|null`: 4.4. Defaults: deploy_wait_minutes 60, auto_close true, outside_issues_per_day 5, reporter_remind_days 7, reporter_silent_days 21, backlog_brief_limit 5, auto_accept false, auto_accept_max_send_back 10; state 'observing', executor 'session', releaseMode 'factory' unless exactly 'active' / 'runner' / 'direct'.
- `forgeCheckNames` -> sorted unique union of `ticket_sources.required_check_names`.
- `firstLook({workspace, product, now}) -> FirstLook`: 3.9.
- `instructionFilesOf(workspace, product) -> {read, multiRepo, files:[{repo,path,lines,reach,warnings}]}`; `read` = any ticket_source of product has `facts_at`; executor from product (`runner` else `session`); `reachOf`/`warningsOf` in `core/instruction-files` (outside); sort repo then path; unknown product -> `{read:false, multiRepo:false, files:[]}`.
- `memoryProducts(workspace) -> [{id, name, riskAreas, repo (first ticket_source by id)}]` ORDER BY name,id.
- `loadTicketRefs(workspace) -> {byId, byMention}`; `resolveMention(refs, repo, number, sigil='#')`: key `{repo}{sigil}{number}`; entries from records directly (`repo#source_number`) and from PRs whose `closes` array contains the record's issue number (key uses PR repo/number, sigil '!' only for gitlab). Direct entries win (processed first). Title fallback `#N`; stage = LIVE ? stage : 'done'.
- `loadTicketRelations(workspace, recordId) -> TicketRelations|null` (null if record has no mirror issue item): groups 'part-of' (this is part of other), 'blocked-by', 'blocks', 'relates-to' (undirected), each sorted by number; `RelatedTicket={itemId,number,title,stage(word),open,recordId}`; `parts:{done,total,tickets:(RelatedTicket&{finished})[]}` via `relations/parts.partsOf` (outside). `searchTickets(workspace, recordId, query) -> Candidate[]{itemId,number,title}`: same product, kind issue, not gone, not self, LIMIT 20; query trimmed, leading `#` stripped; match empty OR number-prefix OR title ILIKE; order exact number first, number prefix next, then number DESC; escapes `\ % _`. `itemOfRecord`, `recordOfItem`.
- `rankChanges(stage:Ranked[], id, afterId|null) -> Ranked[]|null`: 3.8.
- `readImage(id) -> StoredImage|null {workspace, product, record, contentType, bytes}`: `attachments.content` base64 decode; content type sniffed from bytes (`attachmentTypeOf`, outside scope), null if unsupported or no content.
- `loadMockups(recordId)`: mockups (`kind='mockup'`, content not null) of the latest *submitted brief* run of the record, DISTINCT ON caption keeping highest id, ORDER BY id. `loadRunMockups(runId)` and `loadRunAttachments(runId)`: `content IS NOT NULL` ORDER BY id. `AttachmentView={id, caption, screen: screenOf(caption), bytes: byte_size, html: content_type===HTML_TYPE}`.

## 3. State machines and invariants

### 3.1 Row selection (rowsSql)
- LIVE = `waiting_on <> 'nobody' OR parked IS NOT NULL`. Non-live = ended record. Displayed stage = `live ? r.stage : 'done'` (toRow); `ended` null when live else `endedOf(terminal_type) ?? 'closed'`.
- Included rows: LIVE, or `history==='all'`, or `(r.updated_at >= now-7d AND terminal_reason IS DISTINCT FROM 'archived')`. 'week' is the default; only `requests.ts:59` and `chunks.test` pass 'all'.
- `entered_at` = max(created_at of events whose STAGE_ENTRY stage equals the displayed stage) else `r.created_at`; ms truncated.
- `changed_at = date_trunc('ms', greatest(r.created_at, max(event.created_at)))`.
- `verify_rounds` = count of `verify.changes`. `reporter_round` = max `data.round` over `intake.asked`.
- `question_drafted` = `NOT coalesce(max(id of forge.write.done where data.kind='question') > max(id of intake.asked), false)`: true unless a question write completed after the last ask. (Name misleading; consumed as statusOf `questionDrafted`.)
- terminal: last event by id among TERMINAL_EVENTS -> `terminal_type`, `terminal_reason` (data.reason); `terminal_at` = max created_at over terminal events.
- `moves` = jsonb array `{type, at}` of events in MOVE_TYPES = STAGE_ENTRY keys + `brief.submitted` + `brief.changes-requested`, ordered by id.
- live run: `LEFT JOIN stage_runs s ON s.record_id = r.id AND s.status IN ('queued','claimed')` (assumes at most one).
- `step` = `s.steps[-1].text`; `plan_step` = `planStep` of the last step that has one (reverse ordinality); `silent_ms` = now - s.updated_at only when status='claimed'.
- `no_session` per live run: `s.status='queued' AND coalesce(p.executor,'session')='session' AND NOT EXISTS (agent_sessions a: a.workspace_id = s.workspace_id, a.role = s.role, a.disconnected_at IS NULL, a.last_seen_at >= now-10min)`. Runner products never get noSession. TicketRow.noSession only if run role + created_at + no_session (since = run created_at).
- Filters: `ids` (empty -> `AND false`), `without`, workspace, optional product.
- adopted: `data.source.adopted.pr`; `adopted_by` = mirror PR author.
- `title` = mirror issue title else `#{source_number}`.

### 3.2 Constants
`DAY_MS=86_400_000`; `AGENT_SILENCE_MS=10*60_000`; `IDLE_WINDOW_MS=2*60_000`; sessions LIMIT 20; `SIMILAR_LIMIT=3`; ticket search LIMIT 20; `FINDING_CAP=300`; `HANDOFF_CAP=600`; done lane window 7 days; stats medians 30 days; totals 7/30 days; `TOP=3`; insights RANGES [7,30,90]; `LANE_PAGE=30` (app/lib/factory.ts, the caller); first-look stale = 365 days.
STAGES order (from `../events`): intake, brief, build, verify, ship, done.
`STAGE_ENTRY` (event -> stage entered): intake.accepted->brief; brief.approved->build; build.submitted->verify; verify.passed->ship; verify.overridden->ship; verify.changes->build; result.sent-back->build; result.accepted->done; production.approved->done; ticket.closed->done; ticket.done-elsewhere->done; intake.closed->done; brief.discarded->done.
`TERMINAL_EVENTS` = result.accepted, production.approved, ticket.closed, ticket.done-elsewhere, intake.closed, brief.discarded.
`STUCK_REASONS` = failed-runs, verify-rounds, reporter-silent (stuck = `card.card==='question'` and reason in set).
waiting_on values (`WAITING_ON` in record/store; used here): nobody, owner, agents, reporter, author (others may exist; check the record spec).

### 3.3 Status rule table (first match wins; fallback by stage)
1 `ended` -> 'accepted' | 'closed'
2 parked !== null -> 'parked'
3 card.card==='question' && reason==='parked' -> 'parked-on-need'
4 stuck reason -> that reason
5 card !== null -> brief 'brief-needs-approval', result 'result-ready', question 'question'
6 waitingOn==='reporter' -> questionDrafted ? 'question-drafted' : 'reporter-asked'
7 waitingOn==='author' -> 'waiting-on-author'
8 hasRun && !claimed && noSession -> 'waiting-for-session'
9 stage==='verify' && reviewer && claimed -> 'reviewing'
10 hasRun && !claimed -> 'queued'
11 stage==='verify' && !hasRun -> 'waiting-for-checks'
12 stage==='ship' && !hasRun -> 'waiting-for-deploy'
fallback: intake 'triaging', brief 'drafting-brief', build 'building', verify 'verifying', ship 'waiting-for-deploy', done 'closed'.
STATUSES (22): triaging, drafting-brief, building, reviewing, waiting-for-session, verifying, queued, waiting-for-checks, waiting-for-deploy, reporter-asked, question-drafted, waiting-on-author, brief-needs-approval, result-ready, question, failed-runs, verify-rounds, reporter-silent, parked, parked-on-need, accepted, closed.
`stateOf({waitingOn, stuck, hasRun})`: stuck -> 'stuck'; owner -> 'owner'; agents && hasRun -> 'agents'; nobody -> 'none'; else 'others'. STATES = owner, agents, stuck, others (+ 'none').
Card state (`stateOfCard`): `parked !== null` -> 'none'; `noSession !== null` -> 'owner'; else stateOf. In `toCard`, noSession is first nulled unless status==='waiting-for-session'.
Card status input: hasRun = run!==null; reviewer = run.role==='reviewer'; claimed = run.leasedBy != null; noSession = row.noSession!==null.

### 3.4 Card detail text (first match)
card.reason==='parked' -> `Parked: {card.text ?? ''} ({stage})`; run.step; waitingOn==='reporter' && reporterRound!==null -> `Question round {n}`; verifyRounds>0 && stage in (build, verify) -> `Round {verifyRounds+1}`; else null.

### 3.5 card-meta
- `progressOf(planStep, planSteps)`: null if planStep null or planSteps 0; else `{step: min(planStep, planSteps), of: planSteps}`.
- `silentMinutesOf(ms)`: null if null or < 600_000; else floor(ms/60000).
- `backMoveOf(events, adopted)`: fold from `at='intake'`, `approved=false`. Target: brief.approved -> adopted?'verify':'build'; verify.changes -> adopted?null:'build'; result.sent-back -> adopted?'verify':'build'; brief.changes-requested -> approved?'brief':null; else STAGE_ENTRY[type]. After computing target: brief.approved sets approved; brief.submitted / brief.changes-requested clear it. If target null or == at: continue. `back = index(target) < index(at) ? {from: at, at: event.at} : null; at = target`. Returns back + `now:at`. `backFromOf(row)` returns it only if `now === row.stage` (adopted = row.adopted !== null).

### 3.6 Time accounting (time-split.ts) and insights summary
- Replays events with `fold.reduce(state, event, {})` (`initialState`, `reduce`, `State` from `../fold`; fields used: stage, closed, accepted, adopted, merged, deployed, card, brief, note, patch, reviewed, checks). Steps = initial state at `createdAt` + one per event (state after event, `next` = following event).
- `doneAtOf(events, closed)`: null if closed; last index of result.accepted | ticket.done-elsewhere; null if a `result.sent-back` came later; else that event's time.
- `end = max(start, doneAt ?? closedAt ?? now)`; closedAt = last event time (or now if none). `deploys` = any ship.deployed | ship.deploy-stalled event.
- Break points: start, end, every step time, every run createdAt/startedAt/finishedAt that lies in [start,end]; unique sorted. For each interval [from, next): step = last step with `from <= at`; skip if its stage is 'done'; part = `runKind` else `waitOf`; consecutive intervals of the same stage merge into one stay; a stage entered again later is a new stay.
- `runKind(runs, at, end)`: 'agent' if any run has `startedAt <= at < (finishedAt ?? end)`; else 'queued' if `createdAt <= at < (startedAt ?? finishedAt ?? end)`; else null. 'agent' beats 'queued'.
- `waitOf(state, next, deploys)`: null if closed or stage done; card!==null -> 'you'; stage 'brief' -> 'you' iff `brief==='submitted' && note===null && !(next is brief.approved with by 'rule')`; stage 'verify' -> 'ci' iff `patch!==null && reviewed===patch.id && checks==='pending'`; stage 'ship' -> accepted: null; adopted: 'you'; !merged: null; merged: (deploys && !deployed) ? 'ci' : 'you'; other stages null.
- Parts: agent, you, ci, queued. They need not sum to seconds.
- `TicketTime={createdAt, doneAt, closed, seconds=(end-start)/1000, stays:[{stage,seconds,split}], you (sum of split.you), verifyRounds (count verify.changes), sentBack (count result.sent-back), briefsChanged (count brief.changes-requested)}`.
- `summarize(tickets) -> TimeSummary`: `done=tickets.length`; medianSeconds; verifyRoundsPerTicket=mean; verifyRoundsMedian; moreThanOneRoundShare = mean(rounds>1); sentBackShare = mean(sentBack>0); `stages` = non-done stages with >=1 stay: `{stage, stays:count, seconds: median(stay.seconds), split[part] = seconds * sum(part)/sum(stay.seconds)}` (0 when total 0); `largestWait` = max over stage (STAGES order, no done) x part (you, ci, queued) of summed split, strictly greater than current best (first wins ties, best starts 0 so all-zero -> null); `sentence = "{Waiting on you|Waiting on CI|Queued with no agent} is the largest share in {Stage}."`. median: sorted; even count -> mean of two middle; empty -> null.

### 3.7 Cost
- `costOf(runs)`: only claimed runs; priced = costUsd!==null; `{costUsd: null if none priced else sum, measured: priced.length, runs: claimed.length}`.
- `keyOf(run)`: stage 'verify': role 'reviewer' -> 'review' else 'verify'; intake|brief|build -> same; else null (excluded from rows).
- `CostRow` per key in COST_ROWS=[intake, brief, build, review, verify]: runs, measured, costUsd (sum over tickets with any priced run), perTicket = costUsd / (#tickets with cost) or null.
- `CostSummary={rows, total{runs, measured, costUsd, medianPerTicket}, tickets{all, measured}, top:[<=3 most expensive measured tickets: {costUsd, measured, runs, recordId, number, title, verifyRounds, leadSeconds}]}`.
- `modelCostView`: `run_model_cost m` JOIN stage_runs, records; LEFT JOIN `connections c` on (workspace, `c.slug = m.connection`, kind 'llm-provider'); filter `m.day >= (now-days) date string`. Totals per (model, connection): runs = count distinct run_id, requests = sum, failed = sum, cost = sum (null if all null), `unpriced = bool_or(cost IS NULL)`, `unpriced_requests`, `accepted_tickets` (distinct records of that group with an accepted event in range), `accepted_all` (distinct workspace[/product] records with accepted event in range; same on every row). Row: `key = {connection ?? ''}/{model}`, provider = `c.provider ?? 'subscription'`, connection = c.name ?? slug, requests/failed/unpriced rounded, `failedShare = failed/requests` or null, `perAccepted = cost/accepted_tickets` (null if either null/0), `series` = `days+1` daily costs oldest first (ISO date keys; missing -> 0), `share = cost/total` (0 if total 0, null if cost null). Sort: cost desc (null last), then key asc. View: total = sum of non-null; accepted = first row's accepted_all ?? 0; `perAccepted = total/accepted` null if either 0; `hasUnpriced = unpricedRequests > 0`; `failedShare`; `top` = first row if its cost truthy `{model, cost, share}`.

### 3.8 reorder
`rankChanges(stage, id, afterId)`: others = stage minus moving; `at = index(afterId in others)+1` (0 for afterId null); new order = others[0..at] + moving + rest; if order equals current -> `[]`; `between(above, below)`: none/none -> 0; no above -> below-1; no below -> above+1; else midpoint if strictly between else null -> renumber. `renumber(order, base = min(rank of stage))`: rank = base+index, return only changed. Returns null when moving or afterId not in stage.

### 3.9 first-look formulas
- Mirror counts (gone_at IS NULL, workspace+product): issues, open_issues, assigned (open with `jsonb_array_length(assignees)>0`), stale (open and `forge_updated_at < now-365d`), pulls, open_pulls.
- Record counts: ready = stage 'brief' OR (stage 'intake' AND waiting_on 'agents' AND NOT data.source.external); needing = waiting_on 'reporter'; duplicates = has `intake.closed` with reason 'duplicate'; adopted = data.source.adopted set AND that PR is open in mirror.
- Output: `readyForBrief = ready + classified(action 'enter')`; `heldForOutsideAuthor = classified(action 'hold')`; `needingInformation = needing`; `closedAsDuplicate = duplicates`; `withoutActivityForAYear = stale`; `assignedToPerson = assigned`; `closingAnIssue = adopted + loadAdoptions(product).filter(workspace).length`; `notClosingAnIssue = max(0, open_pulls - closing)`; `requiredChecks` = products.required_checks split ',' trim non-empty; `syncCompleted = sources>0 && imported===sources`; `issuesMirrored/pullRequestsMirrored`; `suggestForgeChecks = requiredChecks.length===0 && some repo has requiredChecksOnForge`; `repositories[]` from ticket_sources: `{repo, defaultBranch, branchProtected:'yes'|'no'|'unknown'|null, requiredChecksOnForge, hasAgentsFile, issueForms, readAt}`.

### 3.10 Other invariants
- Workspace isolation: every query scoped by workspace; foreign record -> not found (same text).
- All views are pure functions of (DB, now); ties broken by id.
- Query-count budgets are test-pinned: board incl. relations = 4 queries; stageStats = 4; modelCostView = 2; firstLook "fixed". Keep set-based loading (no N+1).
- `activityOf`: `owner.note` directly after an event folds into the previous row label: after `question.answered` and note starts `Question: ` and contains `\nAnswer: ` -> answer text; option===OWN_ANSWER -> `The owner answered in their own words: {answer}`; else comment = answer.slice(option.length+1); label = comment==='' ? label : `{label}. Comment: {comment}`. Other notes use that same `{label}. Comment: {note}`. `brief.changes-requested` after `brief.approved` (until next submitted/changes-requested) reads `Sent back to Brief: {note}`.
- `failuresOf(events, count)`: last `count` of run.failed|run.expired events (count = folded.failedRuns; 0 -> []). `FailureView={stage, runId:string, reason}`. `plainReason`: regex `^(GitHub|GitLab) [A-Z]+ \S+ -> \d+: ([\s\S]*)$`; take JSON `"message"` value, else whole reason; strip URLs; ensure trailing `.!?`; prefix `{Forge} said: "..."` when forge error. `failureSummary`: all failures have runId 'merge' -> `The merge[ on {forge}] failed once|twice|N times in a row. What should the factory do?`.
- `positionsOf`: only for card question/verify-rounds: `{rounds: count verify.changes, verifier: last finding with status open|fixing capped 300, builder: record.handoff capped 600 (null if ''), handoffRunId: last build run with status submitted|failed}`; cap: `text.length > cap ? text.slice(0, cap-1).trimEnd() + '…', cut:true`.
- `decisionOf`: ask = `question:{reason}` for question cards else card kind; options = card.options (+ OWN_ANSWER, and BACK_TO_BRIEF if canGoBack, for AGENT_ASK) or keys of `DECISIONS[ask]`; DROP_CRITERIA removed unless record has >1 criteria; recommended = valid `suggestion.choice`, else first option (for AGENT_ASK only if first is in VERIFY_EXITS); `suggestedCriteria`, `criteria[{id,text}]`, `dropped`. `unmetAccepted` = criteria not met/waived, only when state.overridden. Consts in `../decisions` (outside).
- `steeringOf`: per request comment `{id, at, author, role, text, readAt}`; readAt = createdAt of first `run.comments.delivered` with `data.through >= id`.
- labels.ts/timeline.ts: exhaustive tables over the event enum (45 types; TS mapped type forces completeness). Keep ONE exhaustive match in Rust. Strings are user-visible: copy verbatim from the source. `timelineOf(event) = {kind: run|owner|factory|criteria|other, tone: neutral|ok|warn|error, state, enters: STAGE_ENTRY[type]}`. Conditional entries: brief.approved (by owner -> owner/'Approved'/ok else factory/'By rule'/ok); checks.finished (passed -> run 'Passed' ok else 'Failed' error); review.submitted (0 findings 'Clean' ok else 'Findings' warn); result.accepted (auto -> factory 'Accepted by the factory' ok else owner 'Accepted' ok); ticket.closed (reason 'closed-on-forge' -> kind other else owner; state 'Closed'); ticket.blocked (reason null 'Unblocked' ok else 'Blocked' warn, factory); criteria.dropped criteria/'Dropped'/warn. Label helper `autoAcceptedText` = `Accepted by the factory: {door}, {met}/{total} met, send-back {round(percent)} %`; comment label excerpt 80 chars, whitespace collapsed, `…` suffix, files suffix ` (N file|files)`.

### 3.11 Relations graph (relations.ts)
- RelationItem: id, number, title, `open = state==='open' && !gone`, gone, stage (record stage or null), recordId.
- `blocks` (only if item is open) = BFS downstream over 'blocks' edges (from -> to), not entering closed nodes, excluding start; `blockedBy` = direct blockers that are open; `parent` = first 'part-of' target of this item (+ that parent's `parts`); `parts` = children (edges where to = item) not gone: `done = count(!open || stage==='done')`, `total`, sorted by number.
- `stageWord`: closed -> 'Closed'; stage null -> 'Not on the board'; else capitalised stage.
- Map includes only records with >=1 relation (blocks, blockedBy, parts or parent non-empty).
- Board `scoped()`: relation 'blocking'|'blocked' + parent 'with'|'without' intersect to an `ids` list; only `parent:'without'` -> `without` list (all with a parent); no match -> `ids: []` -> `AND false`.
- `relationCounts` only counts records that are LIVE (openAmong via LIVE_SQL) in scope.

## 4. Persisted data touched (all read-only)

Column names are the current Payload-generated ones; the new hand-written schema must keep or explicitly map them.

### 4.1 `records` r and TicketRow
id, workspace_id, product_id, stage (intake|brief|build|verify|ship|done), waiting_on, rank (number), card (jsonb StoredCard `{card:'brief'|'result'|'question', reason, options[], suggestion{choice, criteria}, text, ...}`), parked (text|null), data (jsonb TicketRecord: source{forge, repo, number, reporter, reporterRole, adopted{pr}, external, readiness}, type, goal, criteria[{id,text,status}], decisions, findings[{text,status}], handoff, plan.steps[], outOfScope, dropped, visible), source_forge, source_repo, source_number, version, created_at, updated_at.
TicketRow: `{recordId, product{id,name}, repo, number, stage, waitingOn, rank, card, parked, title, enteredAt, verifyRounds, reporterRound, questionDrafted, ended, closedAs, criteria{met,total}, adopted{pr,author}|null, endedAt, type, reporter, createdAt, changedAt, planSteps, moves[{type,at}], run{role,leasedBy,step,planStep,silentMs}|null, noSession{role,since}|null}`. Criteria met = elements of `data.criteria` with `status='met'`.

### 4.2 Other tables
| table | fields used |
|---|---|
| events | id, record_id, type, actor, actor_id, data (jsonb), created_at |
| stage_runs s | id, record_id, workspace_id, stage, role (builder/reviewer/verifier), status (queued, claimed, submitted, failed, expired, released), leased_by, lease_expires_at, steps (jsonb [{at,text,planStep?,output?,status?,files?}]), error, cost_usd, cost_source, input_tokens, output_tokens, model, criteria_checks, context (jsonb {agentsFile{given,cut}, memory[{scope}], similar[]}), created_at, started_at, finished_at, updated_at |
| products p | id, workspace_id, name, slug, state, executor, release_mode, risk_areas, path_sets, required_checks (csv), deploy_checks, deploy_wait_minutes, staging_url, auto_close, intake_excluded_labels, outside_issues_per_day, reporter_remind_days, reporter_silent_days, backlog_brief_limit, auto_accept, auto_accept_max_send_back |
| mirror_items | id, workspace_id, product_id, source_id, repo, number, kind (issue/pr), state (open/closed/merged), title, body, url, head_sha, author, draft, labels (jsonb), assignees (jsonb), closes (jsonb int[]), forge_updated_at, gone_at |
| mirror_checks | item_id, sha, name, status, conclusion, url |
| mirror_comments | id, item_id, author, body, forge_created_at |
| ticket_relations | id, workspace_id, type ('blocks'/'part-of'/'relates-to'), from_item_id, to_item_id |
| ticket_sources | id, product_id, workspace_id, connection_id, repo, facts_at, imported_at, last_polled_at, last_error, default_branch, branch_protected, required_check_names, has_agents_file, issue_form_count |
| connections | id, name, kind (github/gitlab/llm-provider), provider, slug, config (jsonb) |
| repositories | id, product_id, workspace_id, full_name |
| repo_instruction_files | workspace_id, product_id, repo, path, lines, chars |
| agent_sessions a | id, workspace_id, role, label, owner_id, agent_key_id, public_id, capacity, connected_at, last_seen_at, disconnected_at |
| agent_keys k | id, label |
| attachments | id, workspace_id, record_id, run_id, kind ('mockup', ...), caption, byte_size, content_type, content (base64 text) |
| proofs | id, record_id, criterion, kind, source, sha, body, url, attachment_id |
| run_model_cost m | run_id, workspace_id, model, connection, requests, failed, cost, day |

Tables read by helpers outside this dir (needed by the same endpoints): cost-store (`outsideCost`), releases/live (`liveVersionOf`), requests/comments + conversations (`commentsOf`, `commentFilesOf`), intake (facts, candidates, adopt, posted), readiness (not-started, `productOfRecord`), refine/view, relations/parts, mirror/search (`similarItems`), attachments/pairs (`loadShots`, `pairsOf`, `screenOf`), deploy consts.

### 4.3 Totals (totals.ts)
Per-record CTE over records with `updated_at >= now-30d` JOIN events (inner): `terminal = NOT LIVE`; accepted_at = max `result.accepted`; ended_at = max terminal event; sent_back (any `result.sent-back`); asked (any `question.asked`); verify_back / ship_back = counts in last 7d of `verify.changes` / `result.sent-back`. Outputs: `shippedLast7Days` (terminal, accepted_at set, ended>=7d), `finishedLast7Days` (terminal, ended>=7d), `medianSecondsToAccept` (percentile_cont .5 of accepted_at-created_at where accepted>=30d), `firstPassAcceptRate = first_pass/accepted` (accepted >=30d and never sent back), `exceptionRate = asked/ended` (terminal, ended>=30d), `sentBackFromVerifyLast7Days`, `sentBackFromShipLast7Days`. Ratios null at zero denominator.

### 4.4 ProductSettings JSON
`{id, name, slug, state, executor, releaseMode, riskAreas, pathSets: Record<string,string[]>, requiredChecks, deployChecks, deployWaitMinutes, stagingUrl, autoClose, excludedLabels, outsideIssuesPerDay, reporterRemindDays, reporterSilentDays, backlogBriefLimit, autoAccept, autoAcceptMaxSendBack, repositories:[{id,fullName}], sources:[{id, repo, connection (connections.name), importedAt, lastPolledAt, lastError, issuesMirrored, pullRequestsMirrored}]}`.

### 4.5 autoAccepted
Count of `result.accepted` events with `actor='factory' AND actor_id='auto-accept'` and created in range, scoped by workspace/product; `sentBack` = those whose record has a later `result.sent-back` event (by event id).

## 5. Config
No env vars read in this dir. Constants in 3.2. Product behaviour comes from DB columns (4.4). Outside: `webOrigin` + `LANE_PAGE` in app/lib/factory.ts (caller composes `somedayHref`), `STAGING_DEPLOYMENT`/`STAGING_VERSION` in core/deploy.

## 6. Coupling and callers

Replace:
- `@payloadcms/db-postgres` `sql` template + `payload.db.drizzle.execute` -> sqlx `query_as` / `QueryBuilder`. Dynamic fragments (scope, `IN` id lists, `ENTRY_TABLE` VALUES, `TERMINAL_LIST`) -> `= ANY($1)` arrays or QueryBuilder; `STAGE_ENTRY` can be a bound `unnest($types,$stages)` CTE.
- `payload`/`Conn` param -> `&PgPool` (or tx).
- zod row parsing -> sqlx `FromRow` + serde; `z.coerce.number()` -> i64/f64; `z.coerce.date()` -> chrono/time.
- `Buffer.from(base64)` in `readImage` -> base64 crate (or bytea column).
- jsonb operators (`->`, `->>`, `@>`, `?`), `jsonb_array_elements ... WITH ORDINALITY`, `LATERAL`, `percentile_cont`, `FILTER`, row-value comparison: all Postgres-native, keep.
- Types from other areas needed first: `events` (EventType, AppEvent, STAGES, parseEvent), `fold` (reduce/initialState/State), `lifecycle` (fold, canGoBack, canArchive), `record/store` (readRecord, readEvents, StoredCard, WAITING_ON), `record/schema` (TicketRecord), `run/steps` (storedStepSchema, kindOf), `run/schema` (contextSchema, ROLES), `decisions`, `instruction-files`, `intake/*`, `mirror/search`, `readiness/*`, `relations/parts`, `requests/comments`, `conversations/store`, `releases/live`, `attachments/*`, `cost-store`, `lib/people`, `deploy`, `forge/disclosure`.

Callers (grep over apps/server/src + tests, packages/ has none): Next.js pages/actions under `src/app/(app)/(shell)/{inbox,insights,memory,requests,runs,settings,tickets}`; ~110 files under `src/app/(app)/{components,lib}` (most-imported: ticket 27, board 14, product-settings 13, ticket-relations 7, request-access 7, run-feed 6, rows 6, request-story 6, request-status 6, attachments 6); API routes `app/api/attachments/[id]`, `app/api/request-pictures/[id]/[attachment]/[token]` (readImage); core: `alerts/store`, `archive` (closedByAdoptedPull), `auto-accept`, `gate-facts`, `insights/figures`, `insights/outliers`, `readiness/{held-up,tickets}`, `requests/issue-comment`, `retro/history`, `run/context`, `run/mcp/attach-proof`, `steer/{context,intent,turn}`. So views are also consumed server-side (steer/MCP/retro/auto-accept), not only by the UI: implement as Rust library fns with thin JSON handlers.
Composition lives in the caller: `app/(app)/lib/factory.ts#loadFactory` runs `Promise.all` of board (LANE_PAGE=30) + optional parents board (relation scope, parent 'with') + optional parked board (limit 0) + stageStats + holds + somedayCounts + productsIn (Payload `find`, not in views) + relationCounts + capacityOf: this is the board API response. `lib/insights.ts`, `lib/requests.ts`, `lib/ticket.ts`, `lib/stage.ts` compose the others.
Next/Node-only inside views: just `Buffer` (attachments.ts). No env, no `process`, no fetch.

## 7. Reduce candidates

| item | evidence | conf |
|---|---|---|
| `classified.ts` (7 lines) | pure forwarder to `intake/candidates.classify`; callers board.ts, first-look.ts | high |
| accepted/terminal event lists repeated | `ACCEPTED` (rows.ts), `ACCEPTED` SQL tuple (request-list.ts:9), `ACCEPTING` (time-load.ts:7, time-split.ts:24, model-cost-view.ts:5), `TERMINAL_EVENTS` (sql.ts); one const set | high |
| `heldOf`, `doneRecordIds`, `loadMedians`, `loadRunMockups` exported without external callers | grep outside views/ and tests: none | high (visibility only) |
| `sentenceOf` export in insights.ts | only used inside insights.ts (UI components define their own local `sentenceOf`) | high |
| `question_drafted` implemented twice with inverted naming | SQL in rows.ts vs `questionPostedAt(events) === null` in ticket.ts:`statusFor`; unify as `question_posted` | high |
| noSession/"agent silent" logic in 5 places | `noSessionSql` (sql.ts), `run.ts#sessionConnected`, `holds.ts#queuedRows` EXISTS, `ticket.ts#noSessionOf`, `capacity.ts`/`sessions.ts` idle window; one `live_session(workspace, role, since)` query helper | high |
| silence concept in 3 places | `silentSql` + `silentMinutesOf`, `run-health#claimed`, `AGENT_SILENCE_MS` | medium |
| two relation models | `relations.ts` (card graph, `RelatedTicket{number,title,stage,recordId}`) vs `ticket-relations.ts` (`RelatedTicket{itemId,number,title,stage,open,recordId}` with own SQL); both use `stageWord` | medium |
| three keyset-paging implementations | lanes.ts, inbox.ts, request-list.ts; one generic helper | medium |
| `RowFilter.history` 'week'/'all' | `'all'` used only by `requests.ts:59` and `chunks.test`; could be a bool | medium |
| `request-story` re-runs full `ticket()` (~25 queries) to use ~8 fields, then re-reads events/comments | request-story.ts `ticket(...)`, `readEvents`, `commentsOf` | medium-high |
| four run shapes | `RunView` (ticket-parts), `RunPage`, `FeedRun`, `RunCost` | medium |
| `relationCounts` and `board()` both call `loadRelations` per request | factory.ts calls both in one `Promise.all` | medium |
| `timeline.ts` factory helpers (`fixed`, `run`, `owner`, `factory`, `other`) | indirection over a 45-row table; a plain `match` in Rust | low |
| `isMerge`/`failureSummary`/`forgeOf`/`plainReason` | consumed by `app/lib/question-facts.ts` and steer turn text only (tests: failure-facts) | low |
| `insights.ts#median` imported by cost-view.ts | `cost-view -> insights -> time-split` import chain; move `median/mean` to a util | low |
| `searchTickets` LIKE-escape + prefix/ILIKE mix | works, could be single ILIKE | low |
| per-view zod row schemas | 40+ near-identical `z.object` row parsers; replaced by sqlx FromRow | high |

Single-caller but live (keep): `capacityOf`, `recordOfItem`, `forgeCheckNames`, `memoryProducts`, `waitingOnOwner`, `positionsOf`, `decisionOf`, `steeringOf`.

## 8. Tests pinning this area (apps/server/tests; port as checklist)

tests/core, direct: views-board, views-misc, views-move, views-reorder, views-no-session, views-run-page, views-someday, views-stats, views-status, views-timeline, views-activity, views-attachments, chunks, board-scope, card-meta, run-health, run-feed, time-split, sessions-view, ticket-refs, relations-view, ticket-relations-view, insights-view, insights-model-cost, insights-auto-accept, failure-facts, verify-rounds-positions, request-status, request-story, instruction-files, status; helpers: views-harness.ts, ticket-scenario.ts, db.ts, fixtures.ts, figures-seed.ts. Flow/other tests touching views: flow, adopted-flow, archive-flow, deploy-flow, deferred-flow, drop-criteria, epic-parts, fewer-rounds, parked-need, readiness-flow, readiness-held-up, requests-flow, request-comments, steer, stop-run, intake-adopt-enter, auto-accept-rules, checks-live, context-pack. Outside tests/core: tests/checks-panel, product-settings, ticket-ref-text, factory-lib, helpers/ticket-source, tests/ui/{before-after, card-caption, inbox-entries, model-cost, request-rows, request-story}. insights-figures/-outliers/-range pin `src/core/insights`, which consumes `doneTickets`. No package or e2e test imports views.

Checklist to keep:
- [ ] board: every ticket in its stage with status/state/turn; title from mirror; claimed run + "Round N+1"; order rank, entered_at, id; product + workspace filter; held outside-author issues in intake; done dropped after 7 days; owner/stuck counts; four states per stage + live runs; blocks chain counts; plan step progress; stale silent run; back-from stage; closedAs reasons; criteria met count
- [ ] query budgets: board with relations 4, stageStats 4, modelCostView 2, firstLook fixed, windowed lanes/inbox in one query per call
- [ ] board scope: blocking/blocked/parent filters, no-match returns no cards and no SQL error, continue after cursor in lane order, totals match
- [ ] chunks/inbox: exact totals, same order, no row twice across show-more; request bucket paging by last change and SQL counts per bucket
- [ ] move/reorder: single rank write between neighbours when room; top/bottom; renumber when equal ranks or gap not halvable; no-op when already there; refuse foreign workspace/neighbour/stage
- [ ] no-session: board 'waiting-for-session', counts as owner, per-role hold, inbox group 'you' and `blocked`, back to queued when a session connects, Runner products unaffected
- [ ] holds: observing product with waiting tickets, stuck tickets in one hold, per-role queued by stage after 10 min without session, none when nothing queued, runner hold only when run waits, failed sync per workspace only
- [ ] ticket(): full gather; open card with sequence; intake facts only in intake; accepted/closed shown as done; foreign workspace not found; positions only for verify-rounds card (caps 300/600); staging/deploy rules; restorable/archived flags
- [ ] run page: parts list, cost only when asked, handoff only for ended build run, foreign workspace not found, stuck after 10 min, connect offer, PR link only with url
- [ ] status table and 22 statuses; every event type has label + timeline mark; activity comment folding; send-back reading
- [ ] time-split: all 10 behaviours in section 3.6; insights range/product/median/outside cost only from in-range days; cost never invents 0
- [ ] model cost: totals, daily series, share, unpriced-only model has no share, other workspace/old rows excluded, empty view
- [ ] request portal: status words per state, 'Waiting for you' only for creator, mine by forge login or sent id, newest change first; story ordering and content, version/notes after publish; access rules for product owner vs bauherr; scope lookup
- [ ] relations: chain counts, closed blocker not counted/not traversed, parts done/total, stage words; ticket-relations groups, search ordering (exact number first), closed blocker shown 'Closed', foreign workspace null
- [ ] refs: number in repo resolves with one query; unknown/other repo/workspace unresolved; PR resolves to the ticket it closes; GitLab `#N` issue vs `!N` MR
- [ ] sessions: idle/silent/closed/working, newest first, only own and own workspace, capacity slots
- [ ] instruction files: reach per executor, warnings (over 200 lines, AGENTS.md cut-off), nested AGENTS.md not handed
- [ ] first look: counts per workspace, required checks, sync completed, suggest forge checks, unknown protection

## 9. Gotchas and open questions

1. `rank` is a JS number used as a float (midpoint insert, `below-1`). Choose f64 or integer+gap; existing data comes from Payload (import).
2. `LEFT JOIN stage_runs ... live` assumes at most one live run per record; `waitingOnOwner`, `stats.loadCounts`, inbox keys, `rowsSql` would duplicate/count twice otherwise. Enforce with a partial unique index in the new schema (queued/claimed per record) or add `DISTINCT ON`.
3. `questionDrafted` naming is inverted; SQL (ids of `forge.write.done` kind question vs `intake.asked`) and JS (`questionPostedAt` in intake/posted, not in this scope) must be confirmed equivalent before unifying.
4. Non-live rows with no terminal event render `ended:'closed'`, `closedAs:null` (via `?? 'closed'`). Keep or fix deliberately.
5. Time accounting depends on the full event reducer `../fold`; the Rust fold must be the one source (lifecycle spec). Typed event parsing: unknown event types currently throw in `parseEvent`.
6. Timestamps: SQL `date_trunc('milliseconds')` so cursors round-trip through JS Date; Rust must truncate identically (cursor compare `(rank, entered_at, id) > ...`). JSON timestamps are `toISOString()` (`...Z`, ms); `run-feed` sorts them with string compare, so emit exactly that format.
7. jsonb `?` operator (`labels ? 'bauherr:someday'`, `intake_excluded_labels ? ...`) is fine with sqlx `$n`, but `closes @> $1::jsonb` needs a JSON text bind.
8. New schema should use real enums/CHECKs for stage, waiting_on, run status, role, kind, state; import maps Payload values. SQL currently casts `c."kind"::text`.
9. `request-story` `comment-{at}-{author}` id is not unique if two forge comments share timestamp and author; use `mirror_comments.id` in the port (client-visible id change).
10. Open: split the 30-field `TicketView` (one assembler with ~25 sequential queries) into several endpoints, or keep one and use `tokio::try_join!`? Splitting changes React components (ticket page, 27 importers).
11. Open: compute relations only for returned rows instead of the whole workspace map per board request (keep the 4-query budget).
12. Open: authz is not in views except `request-access` (`mayOpenRequest`); the API layer must call it before `requestStory`/`requestPage`; `withCost` on `runPage` is decided by the caller (Admin only).
13. Open: `insightsPage.outside` needs `cost-store` shape `{days: Record<'YYYY-MM-DD', usd>}` (not in scope).
14. Open: JSON shapes of `HeldItem`, `IntakeFacts`, `ItemHit`, `RefinementView`, `LiveVersion`, `RequestComment`, `CommentFile`, `Pair`, `NotStarted`, `StoredStep` come from other specs.
15. Open: `instruction-files` sorts with JS `<` (UTF-16 order), Rust byte order differs only outside the BMP; ignore unless test data needs it.
16. `loadTotals` inner `JOIN events`: records without events are excluded; keep, or all records always carry an intake event.
17. `openAmong`/`relationCounts` counts only LIVE records in scope; relations of ended tickets contribute nothing to the board filters.
