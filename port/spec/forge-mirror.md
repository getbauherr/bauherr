# Spec: forge-mirror (apps/server/src/core/forge + apps/server/src/core/mirror)

Paths relative to `apps/server/src/core/`. Source is the authority; line numbers omitted.

## 1. Purpose and inventory

Purpose: `forge/` = every write to the forge (GitHub/GitLab) for a record, gated by Product state and audited as events, plus rate-limit/outage holds, pure text builders and stack queries. `mirror/` = a Postgres copy of forge issues/PRs/comments/checks kept fresh by polling, plus the "react" step that turns mirror changes into engine events.

| File | Lines | Role |
|---|---|---|
| forge/writer.ts | 224 | `createWriter`: all write operations (public facade) |
| forge/write-session.ts | 56 | `open` (load+guard) and `perform` (started/call/done/mirror) |
| forge/write-store.ts | 161 | SQL: load rows, save labels/closed/head/status-comment, find issue by reference |
| forge/relation-writes.ts | 56 | add/remove relation edge, optionally mirrored on forge; `linkSeries` |
| forge/release-writes.ts | 30 | draft/publish release, start deploy (guarded pass-through) |
| forge/disclosure.ts | 34 | disclosure line, body hash, label namespace + stage-label plan |
| forge/errors.ts | 18 | WriteError family, `assertActive` |
| forge/limits.ts | 149 | forge hold (rate-limit/outage), budget, poll gating; state in `connections.forge_limits` |
| forge/merge-pending.ts | 23 | `MergePending`, `settleMerge` (transient merge errors) |
| forge/merge-refusal.ts | 19 | `isFixableRefusal` regex |
| forge/branch-update.ts | 24 | `bringUpToDate` (retarget + merge base into head) |
| forge/stack.ts | 45 | stacked-PR queries |
| forge/reader.ts | 33 | read-only forge view types + `readerFor` |
| forge/pull-description.ts | 22 | PR title/body text |
| forge/review-text.ts | 11 | review comment text |
| forge/status.ts | 25 | status-comment markdown |
| mirror/sync.ts | 142 | poll loop `syncSources`, `storeIssue/storeRelations`, periodic lookback/reconcile |
| mirror/pulls.ts | 162 | PR sync, mergeability, deploy checks, reconcile |
| mirror/store.ts | 231 | SQL upserts/queries for items/comments/checks, gone flags, mirror delete |
| mirror/source-store.ts | 96 | `ticket_sources` rows, cursor, finish |
| mirror/map.ts | 128 | forge DTO -> row mappers, batching/time helpers, `errorText` |
| mirror/facts.ts | 105 | repo facts (default branch, protection, AGENTS.md, ...) |
| mirror/instruction-files.ts | 56 | instruction-file inventory |
| mirror/merge-store.ts | 45 | PRs needing mergeability read; save result |
| mirror/item.ts | 31 | `refreshItem` single-item refresh |
| mirror/react.ts | 153 | pure reactions: mirror state -> AppEvent[] |
| mirror/react-store.ts | 153 | SQL: build `ReactInput`, find records |
| mirror/react-run.ts | 55 | locked react + advance + effects |
| mirror/search.ts | 105 | full-text search + similar items |
| mirror/match.ts | 23 | tsquery fragments (word filter) |
| mirror/collections.ts | 132 | Payload collection defs (schema source) |
| mirror/row-values.ts | 5 | `iso`, `instant`, `count` helpers |

## 2. Public surface (used by other areas)

### 2.1 `createWriter(payload, deps = defaultDeps)` -> `ForgeWriter`
`WriterDeps = { backend(connectionId) -> Backend{tickets(repo), forge}, now() }`. `Target = {recordId, itemId}`, `ProductTarget = {workspace, product}`. Callers: core/effects.ts (all record writes), core/releases/run.ts, core/requests/*, core/alerts/receive.ts, core/readiness/ticket.ts, core/retro/apply.ts, jobs/engine-deps.ts (merge), jobs/runner/plan.ts+deps.ts (openPullRequest), relation-actions.ts, core/relations/{keep,relate}.ts.

All record writes go: `open` -> `perform`. Observing Product => `ProductObserving` thrown, no forge call, no event (gate in `open`/`assertActive`).

| Method | Item kind | Forge call(s) | Mirror write | Notes |
|---|---|---|---|---|
| setStageLabel(target, stage) | issue | `tickets.get` then `addLabels`/`removeLabels` per `planStageLabels` | `mirror_items.labels` = plan.next | event kind `stage-label` |
| upsertStatusComment(target, body) | issue | `comment` if no `status_comment_id` else `updateComment` | `records.status_comment_id/hash`; comment upsert | no-op (no event) if id set and `hashBody(disclosed(body))` equals stored hash; kind `status-comment` |
| postQuestion(target, body) | issue | `comment(disclosed(body))` | comment upsert | kind `question` |
| commentOnTicket(target,{key,body}) | issue | `listComments` first; if any body includes `<!-- bauherr:comment:KEY -->` return; else `comment(disclosed(body)+"\n\n"+marker)` | comment upsert | idempotent by marker; kind `comment` |
| mergePullRequest(target, expectedHeadSha) -> mergeSha | pr | `getPullRequest`; `HeadMoved` if `headSha != expected`; `markPullRequestReady` if draft; `mergePullRequest(repo,n,{method:'squash',expectSha})`; on error `settleMerge` | `state='merged'`, `forge_closed_at=now` | kind `merge` |
| updatePullRequestBranch(target, retarget) -> BranchUpdate | pr | `bringUpToDate` | `head_sha` only if `updated` | kind `update-branch` |
| openPullRequest(target, NewPullRequest) -> PullRequest | issue | `forge.openPullRequest(repo,{...input, body: disclosed(body ?? '')})` | `upsertItem(itemFromPull)` | kind `pull-request`; target item is the issue |
| reviewPullRequest(target, body) | pr | `forge.reviewPullRequest(repo,n,{body: disclosed(body), comments: []})` (returns Comment) | comment upsert | kind `review`; no approval |
| closeIssue(target, CloseReason) | issue | `tickets.close` | `state='closed'`, `forge_closed_at` | kind `close` |
| reopenIssue(target) | issue | `tickets.reopen` | `state='open'`, `forge_closed_at=NULL` | kind `reopen` |
| openIssue(ProductTarget,{title,body,reference}) -> Ticket | - | `tickets.get(earlier)` if mirror has issue ending with `Reference: <reference>`, else `tickets.create({title, body: disclosed(body+"\n\nReference: ref")})` | `upsertItem(itemFromTicket)` | no event (no record); idempotent by reference |
| commentOnIssue(ProductTarget, number, body) | - | `tickets.comment(disclosed(body))` | none | no event, no mirror |
| openIssues(ProductTarget, SeriesIssue[]) | - | `openIssue` each in order; then per `relations[{type, with}]` (`with` = index into input array) `linkSeries` | edge insert | throws `TargetNotFound` if an item is unmirrored |
| draftRelease/publishRelease/startDeploy (releaseWrites) | - | `forge.draftRelease(repo,{tag,sha,name,body})`, `publishRelease(repo,id,{body})`, `startDeploy(repo,{workflow,ref,inputs})` | none | guarded by `assertActive`; repo = first `ticket_sources` row of product |
| addRelation/removeRelation(recordId, Edge) | issue | forge link sync only if relation type has `forge` spec | `insertEdge`/`deleteEdge` | see 3.5 |

`perform` event kinds are `WRITE_KINDS` (events.ts): `stage-label, status-comment, question, merge, close, pull-request, review, reopen, relation-add, relation-remove, comment, update-branch`.

### 2.2 Pure helpers
| Export | Behaviour |
|---|---|
| `DISCLOSURE` = `_AI-generated by Bauherr. Not a maintainer decision._`; `disclosed(body)` | trim; strip leading DISCLOSURE once; return `DISCLOSURE\n\n<rest>` |
| `hashBody` | sha256 hex |
| `NAMESPACE='bauherr:'`, `STAGE_PREFIX='bauherr:stage:'`; `planStageLabels(current, stage)` | wanted=`stageLabel(stage)` (adapters); add=[wanted] unless present; remove=all current labels starting `bauherr:stage:` except wanted; `assertNamespaced` over add+remove; next = current minus remove plus add (order kept, add appended) |
| `assertNamespaced` | throws `LabelOutsideNamespace` if any label not starting `bauherr:` |
| `pullTitle(record)` | goal whitespace-collapsed+trimmed; `''` -> `Fix #<source.number>`; else first 120 chars |
| `pullDescription(record)` | lines: `## Goal`, goal, ``, then `## Acceptance criteria` + `- text` per criterion + `` (omitted if none), `## Out of scope` + bullets + `` (omitted if none), `Closes #<source.number>`; joined `\n` |
| `reviewText(headSha, findings, criteria)` | header `Verification of <sha[0..7]> asks for changes:`; then `- <text> (<evidence.kind>: <evidence.pointer>)` per finding with status `open`; then `- <text> (<status>)` per criterion with status in `open|partial|missing`; joined `\n` |
| `renderStatus({record,stage,pr,changedAt,conflict})` | blocks joined `\n\n`: `**Goal:** <goal or "not written yet">`; `**Stage:** <STAGES joined " › ", current in **bold**>`; `**Criteria:** N of M met` (status `met`); `**Pull request:** #n or "none yet"`; `**Last change:** <changedAt or "none yet">`; if conflict!=null `**Waiting on the author:** the branch conflicts with <conflict>.` |
| `isFixableRefusal(error)` | `HeadMoved` instance OR message matches (case-insens) `out of date|not up to date|\bbehind\b|not mergeable|conflict|cannot be (cleanly )?(merged|created)|head branch was modified|head moved|sha does not match` |
| `settleMerge(forge, repo, n, error)` | rethrow unless GithubError with `status>=500` or (`status==405` and message ~ /merge already in progress/i); then `getPullRequest`: merged+mergeSha -> `{mergeSha}`; open -> throw `MergePending(error.message)`; else rethrow original |
| `bringUpToDate(forge, repo, n, retarget)` | pull=getPullRequest; base = retarget ? repo.defaultBranch : pull.base; if differ `retargetPullRequest`; `getBranch(base)` null -> `TargetNotFound`; `mergeIntoBranch(repo, pull.head, branch.sha)`: conflict -> `{kind:'conflict', base}`; merged.sha==pull.headSha -> `{kind:'current', headSha}`; else `{kind:'updated', headSha:new}` |

### 2.3 Hold/limits (`forge/limits.ts`)
Constants: `OUTAGE_PAUSE_MS=120000` (2 min), `LOW_BUDGET=0.2`, `LOW_BUDGET_POLL_MS=300000` (5 min).
| Fn | Behaviour | Callers |
|---|---|---|
| `readLimits(conn)` | `{kind, ...forge_limits}`; missing row -> `kind:'github'` | tests, internal |
| `holdOf(conn, now)` -> `Hold{until,reason,message}`/null | hold exists iff `pausedUntil` and `pauseReason` set and `until > now`. message: rate-limit `"<GitHub|GitLab> limit reached, resumes at HH:MM UTC"`, outage `"<Forge> is not answering, retrying at HH:MM UTC"` (GitLab iff kind=='gitlab') | readiness/refresh.ts |
| `holdForError(conn, error, now)` | `ForgeRateLimited` -> hold until `error.resetAt` reason `rate-limit`; `isForgeOutage` -> now+2min reason `outage`; else null. Never shortens: if existing hold `until >= new` keep it. Writes jsonb merge `{pausedUntil, pauseReason}` AND bumps `connections.updated_at` | sync.ts |
| `holdOfRecord(recordId, now)`, `holdForRecordError(recordId, error, now)` (only acts on rate-limit/outage errors) | resolve connection via record->product->`ticket_sources.connection_id` (first match) | engine.ts, effects.ts, runner/work.ts |
| `holdOfProduct({workspace,product}, now)` | first source (by id) of product | releases/run.ts |
| `activeHolds(workspace, now)` | holds of connections in workspace with `pausedUntil > now`, ordered by id | app page.tsx (home) |
| `saveBudget(conn)` | reads in-process `budgetOf(String(conn))` from adapters (Map, header-fed) and jsonb-merges `{limit, remaining, resetAt, observedAt}`; does NOT bump updated_at | sync.ts |
| `isLowBudget(limits, now)` | `limit>0 && remaining/limit < 0.2 && (resetAt==null || resetAt>now)` | settings/health page |
| `pollWaits(source, now)` | true if hold active; else if low-budget and `ticket_sources.last_polled_at` within 5 min of now | sync.ts |

### 2.4 Stack (`forge/stack.ts`; only engine.ts)
- `stackBaseOf(stored, pr)` -> `{number, open}|null`: find mirror PR `b` in same workspace+repo where `b.head_ref = c.base_ref` and `b.number <> pr` (highest number wins); `number` = linked record's `source_number` if a record has `pr=b.number`, else PR number; `open` = `b.state=='open'` AND NOT (linked record folded `closed !== null`).
- `stackedOnRecord(stored)` -> record ids: records at `stage='ship'` whose PR's `base_ref` equals this record's PR `head_ref` (children stacked on me).

### 2.5 Reader (`forge/reader.ts`)
`readerFor(connectionInput)` -> `{tickets(repo): Pick<TicketSource,'list'|'get'|'poll'|'listComments'>, forge: ReadForge}`; `ReadForge` = Pick of Forge with read methods only: listOpenPullRequests, getPullRequest, getBranch, listChecks, getRepository, requiredChecks, isBranchProtected, fileExists, getFile, countIssueForms, listFiles, listTags, releaseByTag, listReleases, tagSha, getCommitDate, latestDeployment, commitEndpoint, canWrite. Callers: retro-start, retro/converse+history, runner/deps, sync.

### 2.6 Mirror
| Export | Behaviour | Callers |
|---|---|---|
| `syncSources(payload, {reader, now, afterStored?})` -> `{synced, failed, paused}` | job `sync-mirror` body; see 3.2 | core/jobs.ts (scheduled task, concurrency key `sync-mirror`, retries 0) |
| `refreshItem(source, reader, {kind,number}, now)` -> touched ids | single refresh: PR -> `storePull` + `syncDeployChecks(number)`; issue -> `storeIssue` + `storeRelations` | core/jobs.ts task `MIRROR_ITEM` (concurrency key `mirror-item:<source>:<kind>:<number>`, `supersedes:true`, retries 0; input `{source,kind,number}`); queued by hooks/queue |
| `reactToItems(deps, itemIds)`, `reactToOpenRecords(deps)` | see 3.4 | jobs/intake.ts |
| `searchItems({workspace, product?, query, kind?, state?, limit})` -> `ItemHit[]` | tsvector `to_tsvector('simple', title||' '||body)` @@ `websearch_to_tsquery('simple', query)`; order rank desc, `forge_updated_at` desc nulls last, id; excludes `gone_at`. Hit `{id,repo,number,kind,title,state,url(''if null),rank}` | run/mcp/search.ts |
| `similarItems(itemId, limit, kind?)` | words = unique lowercase `[\p{L}\p{N}]+` of own title with >= 4 chars (`MIN_WORD_LENGTH=4`); same workspace+product, not self, not gone; matches any word; requires shared "content words" >= `least(2, count(content words))` and >=1 content word (`MIN_SHARED_WORDS=2`); content word = non-stopword in BOTH `english` and `german` configs (`numnode(plainto_tsquery(cfg, w)) > 0`); order shared-count desc, rank desc, forge_updated_at desc, id desc. Unknown item or no words -> [] | SideColumn.tsx, intake/facts-store, run/context, views/ticket |
| `deleteSourceMirror(source)`, `deleteProductMirror(product)` | tx: delete `mirror_checks`, `mirror_comments` of those items, then `mirror_items` | product-handlers.ts |
| `refreshFacts(source, forge, now)` -> error text/null | see 3.3 | readiness/refresh.ts |
| `mirrorCollections` | schema defs, see 4 | core/collections.ts |
| `errorText(e)` | message or String(e), cut to 1000 chars | write-session, sync |
| `STAGING_DEPLOYMENT='Staging deployment'`, `STAGING_VERSION='Staging version'` (from deploy.ts) | synthetic check names written into `mirror_checks` | pulls.ts |

## 3. State machines and invariants

### 3.1 Write protocol (`perform`), order is load-bearing
1. `open`: load row (`mirror_items` JOIN `records` JOIN `products` JOIN `ticket_sources`; row must satisfy `records.product_id = items.product_id` else `TargetNotFound`); `assertActive` (`products.state == 'active'` else `ProductObserving`); `row.kind` must equal expected (`WrongItemKind`).
2. Append event `forge.write.started {kind, target:{repo,number}}` actor `factory`.
3. `call` forge. On throw: append `forge.write.failed {kind,target,reason:errorText}` then rethrow.
4. Append `forge.write.done`.
5. `mirror` step (DB). Not transactional with 3/4: forge change can succeed and mirror step throw (next sync repairs).
Invariants: observing Product -> zero forge calls, zero events (tested). Never touches another Product's record (join on product).
Label rule: only `bauherr:*` labels ever added/removed; only one `bauherr:stage:*` label kept.
Idempotency: status comment by body hash; ticket comment by HTML marker (read from forge); openIssue by `Reference: <ref>` suffix in mirror body (`rtrim(body, ' \t\r\n') LIKE '%<escaped ref>'`, `\ % _` escaped, newest number wins; "memory 1" must not match "memory 12"); mergePullRequest by `expectSha` + `settleMerge`.

### 3.2 Sync (`syncSources`)
Constants: `BATCH=50` items per poll/pr pass, `PAGE=50` (open PR listing), `RECONCILE_PAGE=100`, `LOOKBACK_HOURS=6`, `LOOKBACK_EVERY_MS=3600000`, `RECONCILE_EVERY_MS=86400000`.
Per live source (sources joined to workspaces with `archived_at IS NULL`, ordered by id), sequential:
1. `pollWaits` true -> `paused++`, skip.
2. `syncOne`:
   a. `pollIssues(since=source.cursor)`: `tickets.poll(since)` -> changes[{id,number,updatedAt}] (ordered ascending by updatedAt assumed); drop those already current (`known && !gone && known.updatedMs == Date.parse(updatedAt)`); `takeBatch(fresh, 50)` (cut at 50 but extend to include ALL items with same `updatedAt` as the 50th; `truncated` if cut); store each issue (item upsert + comments since `latestCommentAt` + upsert) then, after all, `syncRelations`; cursor reached = last of batch if truncated else last of all changes.
   b. cursor = `laterOf(source.cursor, reached)`; if moved: `saveCursor` immediately.
   c. `syncPulls`: loop pages of open PRs; `pending = pullsAwaitingChecks`; changed = PRs in `pending` or not current; store up to `50 - stored`; stop when `stored>=50` or page shorter than PAGE or (imported and no changed on page). `fresh` counts those not previously current. `storePull` = upsert item + (if headSha != '') `listChecks(headSha)` upsert.
   d. `syncMergeability`: for PRs awaiting (open, head+base set, linked record with `waiting_on <> 'nobody'` and stage in `verify|ship`): cache base sha per baseRef (`getBranch`); skip if base missing or `merge_check == "<head>@<base>"`; else `getPullRequest`; `merge_check = mergeable===undefined ? null : "<head>@<base>"`; `conflict_sha = head` iff `mergeable===false` (touched).
   e. `syncDeployChecks` (see below).
   f. `idle = !truncated && stored==0 && fresh==0`.
   g. `periodic` only if `importedAt != null`: lookback (if cursor!=null and due >1h): re-poll from `cursor - 6h`; set `lookbackAt=now` only if not truncated. Reconcile if due >24h: `reconcile`, set `reconciledAt`.
   h. Facts refresh if `factsAt == null` OR (imported AND reconcile due) -> `refreshFacts`; returns error string stored as `last_error`.
   i. `finishSource`: coalesce-update cursor/lookback_at/reconciled_at/imported_at, set `last_error` (= facts error or null), `last_polled_at=now`. `importedAt=now` set when `!imported && idle` (first import complete).
   j. `afterStored(source, touchedItemIds)` (-> reactToItems), `synced++`.
3. Catch: `holdForError`; if resulting hold reason is `rate-limit` -> `paused++` and NO error recorded; else (incl. outage) `failed++` and `finishSource({error: errorText, polledAt: now})` (cursor kept).
4. After every source (success or failure): `saveBudget(connection)`.
Failure isolation: one source's failure does not stop others; missing reader recorded as that source's error.
`syncDeployChecks(number?)`: for records at `stage='ship'`, `waiting_on='agents'`, Product has non-blank `deploy_checks` or `staging_url`, with latest `ship.merged` event sha: `listChecks(sha)` upserted on the PR item; if staging_url non-blank and `latestDeployment(repo,'staging').sha == sha`: row `Staging deployment` (pending -> in_progress/null conclusion; else completed/state) and if state `success` `commitEndpoint(repo,{url,sha})` truthy -> `Staging version` completed/success else in_progress. Marks item touched.
`reconcile`: open set = open issues (`tickets.list({state:'open'})`) + open PRs (pages of 100). For gone-flagged numbers present in open set -> `clearGone`. For each locally open, non-gone item not in open set: refresh (PR `getPullRequest`, issue `tickets.get`) and upsert; on ANY error -> `setGone(now)`.
Gone: `gone_at` set; excluded from search/react/queries; cleared by upsert (`gone_at=NULL`).
Upsert idempotency: `ON CONFLICT (workspace_id, repo, number)` rewrites data columns, `synced_at`, `source_id`, `product_id`, `gone_at=NULL`; `updated_at` bumped only if data changed or was gone (row-value `IS DISTINCT FROM`). Comments conflict key `(item_id, forge_id)`, bump when `(author, body, forge_updated_at)` differs. Checks key `(item_id, sha, name)`, bump when `(status, conclusion, url, forge_updated_at)` differs. `updated_at` doubles as the "poll version" for UI live polling (test checks-live).
`pullsAwaitingChecks`: open non-gone PRs with head sha, linked to a record (`records.pr = number`, `waiting_on <> 'nobody'`) where: no check rows for head, OR any not `completed`, OR any name in `products.required_checks` (comma list, trimmed) missing.

### 3.3 Facts
`readFacts(repo, forge)`: `getRepository.defaultBranch`; `fileExists('AGENTS.md')` + `getFile` -> `cutAgentsFile` (`AGENTS_FILE_MAX=12000`; if longer: take first 12000 chars, cut back to last `\n` if index>0, `cut=true`); `listFiles` (errors -> null listing); `isBranchProtected` (true/false/null -> `yes|no|unknown`); `requiredChecks` names; `countIssueForms`; instruction files = listing paths matching `(^|/)AGENTS.md$`, `(^|/)CLAUDE.md$`, `^.ai/rules/.+`, `^.claude/skills/.+`, `^.claude/agents/.+`, `^.cursor/rules/.+`, `^.github/copilot-instructions.md$`; sorted, first `INSTRUCTION_FILE_LIMIT=100`; each `getFile` -> `{path, lines (0 if empty else count after trailing \n strip), chars}`; errors -> null; risk suggestions = `suggestRiskAreas(paths)` (readiness area) or null. Forge call budget: five per source (tested).
`saveFacts`: UPDATE `ticket_sources` (default_branch, branch_protected, required_check_names jsonb, has_agents_file, agents_file, agents_file_cut, issue_form_count, facts_at); `saveSuggestions`; if instruction files: delete+reinsert `repo_instruction_files` for (workspace, product, repo) with `synced_at`, `commit`. Failure -> keep old facts, return error text; first failure stores no facts but issues still sync.

### 3.4 React (mirror -> engine events)
`reactToRecords(deps, ids)` per record id sequentially: `reactLocked` in `inLockedRecord(tx)`: read record + events, `fold(events, foldOptions(config))`; skip if (`closed !== null && closed !== 'archived'`) or `stage=='done'`; `loadReactInput`; `react(input)`; append each derived event (actor `reporter` for `reporter.replied`, else `factory`); if derived contains `pull.adopted` or `pull.conflicted`: `releaseLive(tx, record, now, 'verify')` and for each released run equal to `state.run.runId` append `run.released {stage, runId}`. After tx: if any event appended -> `advance(recordId, deps)`; if `pull.conflicted` -> `runEffects(deps, id, [{kind:'status'}])`.
`react(input)` order: if `closed in ('archived','closed-on-forge')` -> only `issueReopened`. Else compute `[...pullClosed, ...issueClosed]`; if any -> return FIRST only. Else concat in order `[reporterReplied, checksFinished, pullConflicted, pullMerged, headMoved, deployFinished]`.
Reactions (inputs: record, state(fold), postedAt, issue, pull, comments, checks, requiredNames, deploy, closeWritten):
| Reaction | Guard | Event |
|---|---|---|
| reporterReplied | `state.reporter.waiting` and `postedAt!=null`; a comment by `record.source.reporter`, body NOT starting with DISCLOSURE (trimStart), `createdAt > postedAt` | `reporter.replied {}` |
| checksFinished | `state.checks=='pending'`, patch!=null, pull!=null, `pull.headSha == patch.headSha`; outcome != pending | `checks.finished {patchId, passed}` |
| pullConflicted | patch!=null, pull open && `conflicts` (conflict_sha == head_sha), not (adopted && pull.headSha != patch.headSha), not merged, stage in verify/ship, `state.conflict.patchId != patch.id` | `pull.conflicted {patchId, base: pull.baseRef}` |
| pullMerged | stage in (`ship`; adopted: `verify`,`ship`), not `state.merged`, pull merged with mergeSha | `ship.merged {sha}` |
| headMoved | adopted, patch!=null, pull open, headSha non-null and != patch.headSha | `pull.adopted {pr, headSha, patchId:"adopted:<sha>"}` |
| deployFinished | deploy wait != null | any named check failure (completed, non-passing, updatedAt > since) -> `ship.deploy-stalled {reason:'failed', checks}`; all named success -> `ship.deployed {}`; else if `deployOverdue(since, now, limitMinutes)` -> `ship.deploy-stalled {reason:'overdue', checks: unresolved}` |
| pullClosed | adopted && pull.state=='closed' | `ticket.closed {reason:'closed-on-forge'}` |
| issueClosed | not settled (settled = closed!=null, merged, sentBackAfterMerge, adopted&&pull merged, stage ship/done) and issue.state=='closed' | `ticket.closed {reason:'closed-on-forge'}` |
| issueReopened | (closed=='archived' && `closeWritten`) or (closed=='closed-on-forge' && !(adopted && pull closed)); and issue open | `ticket.restored {}` |
Check state: passing conclusions `success|neutral|skipped`. With `requiredNames`: failed if any required-name check `completed` and not passing; passed iff every required name has >=1 check and all completed; else pending. Without: pending if none or any not completed; passed iff all passing else failed. `requiredNames = config.requiredCheckNames ?? []`.
`loadReactInput`: issue = non-gone mirror item (workspace, source.repo, source.number); null -> no reaction. pull = item `state.patch.pr`. comments = all `mirror_comments` of issue. checks = pull's checks at `patch.headSha`. deploy wait only if `next(record,state,config)` is `{kind:'wait', on:'deploy'}`, `deploySince(events) != null`, patch, `state.mergeSha != null`, pull found: checks at `state.mergeSha` + `{names: config.deployNames, since, limitMinutes: config.deployWaitMinutes, now, checks}`. `closeWritten` = a `forge.write.done` with data.kind `close` after the last `ticket.closed` event. `postedAt = questionPostedAt(events)` (intake area).
`recordsOfItems(itemIds)`: records in same workspace+repo where item is the record's issue (`kind='issue' and number = source_number`) OR item is a PR and (record stage in `verify|ship` OR (`data->source->adopted` not null AND `records.pr = number`)).
`openRecords()`: records with `stage <> 'done'` and (`waiting_on <> 'nobody'` OR `parked` not null OR last event of type `ticket.closed|ticket.restored` has `data.reason in ('archived','closed-on-forge')`), ordered by id.

### 3.5 Relations on forge
`changeRelation(ctx, recordId, edge, add|remove)`: `typeOf(edge.type)`, `normalised(edge,type)`; both items must be mirrored (`TargetNotFound`); on add `checkNewRelation(workspace, edge)`; if type has no `forge` spec -> only DB edge insert/delete; else both tickets must share repo (`RelationRefused`), `mine`= to-ticket if `forge.ticketIs=='to'` else from; `open(issue)`+`perform` kind `relation-add|remove` with call `syncForgeLink(tickets,type,{field,mine:number,other:number},change)` then mirror = DB edge. `linkSeries` = same without event/guard (used by `openIssues`; checks `checkNewRelation`).

## 4. Persisted data (touched here)

Mirror tables (defined in mirror/collections.ts; all have `workspace_id` via the multi-tenant plugin although the field is not declared here; unique indexes listed; `createdAt/updatedAt` implicit; collections are read-only to users `create/update/delete: false`, read = `isBauherr(user)`):
| Table | Fields |
|---|---|
| mirror_items | source->ticket_sources, product->products, repo text, number int, kind text (`issue|pr`), title, body, state (`open|closed|merged`), author, author_trusted bool, author_is_bot bool, labels jsonb string[], assignees jsonb string[], url, forge_created_at, forge_updated_at, forge_closed_at, head_sha, head_ref, base_ref, conflict_sha, merge_check (`"<head>@<base>"`), merge_sha, closes jsonb number[], draft bool, synced_at, gone_at. UNIQUE (workspace, repo, number) |
| mirror_comments | item->mirror_items, forge_id text, author, body, forge_created_at, forge_updated_at. UNIQUE (item, forge_id) |
| mirror_checks | item->mirror_items, sha, name, status, conclusion, url, forge_updated_at. UNIQUE (item, sha, name) |
| ticket_relations | from_item, to_item, type. UNIQUE (from, to, type). Written by relations area; only defined here |
| repo_instruction_files | product, repo, path, lines, chars, commit, synced_at. UNIQUE (workspace, product, repo, path) |
| release_notes | product, version, items jsonb, internal_count int default 0, generated_at. UNIQUE (product, version). Not used in this scope (releases area) |
| product_releases | product, version, sha, state, steps jsonb, body, tickets jsonb, forge_release, failure, claimed_at. UNIQUE (version, product). Not used in this scope (releases area) |

Foreign columns read/written by this area:
| Table.column | Use |
|---|---|
| connections.id, kind (`github|gitlab`), workspace_id, forge_limits jsonb `{limit, remaining, resetAt|null, observedAt, pausedUntil, pauseReason('rate-limit'|'outage')}`, updated_at | holds, budget |
| ticket_sources.id, workspace_id, product_id, connection_id, repo, cursor (text, ISO updatedAt of last polled change), lookback_at, reconciled_at, imported_at, facts_at, last_error, last_polled_at, default_branch, branch_protected (`yes|no|unknown`), required_check_names jsonb, has_agents_file, agents_file, agents_file_cut, issue_form_count | sync state, facts |
| workspaces.archived_at | live-source filter |
| products.id, name, state (`active` else observing), workspace_id, required_checks (comma text), deploy_checks (comma text), staging_url | write gate, check awaiting, deploy |
| records.id, workspace_id, product_id, source_repo, source_number, pr, stage, waiting_on (`nobody|agents|...`), parked, data jsonb (`source.adopted`), status_comment_id, status_comment_hash, updated_at | linking mirror to records |
| events.record_id, id, type, data jsonb | `forge.write.*`, `ship.merged`, `ticket.closed|restored` queries; `appendEvent`, `readEvents`, `fold` from record/engine areas |

## 5. Config
No env vars read in this scope (grep of `process.env` is empty). Constants only: 2 min outage pause, 20 % budget / 5 min poll, batch 50, page 50/100, lookback 6 h/1 h, reconcile 24 h, agents file 12 000 chars, instruction files 100, title 120 chars, min word 4 / min shared 2. Per-config: `config.requiredCheckNames`, `config.deployNames`, `config.deployWaitMinutes` (lifecycle `Config`). Schedule of `sync-mirror` is passed in from outside (README says every minute; test `checks-live` pins "syncs pull requests every minute").

## 6. Coupling to replace

| Coupling | Where | Port |
|---|---|---|
| Payload `payload.db.drizzle.execute(sql...)` (raw SQL everywhere; no Payload collection API used except `collections.ts` defs) | all store files | sqlx queries; schema in migration SQL |
| `@payloadcms/db-postgres` `sql` tag, `sql.join`, `sql.identifier` | store, match, search | sqlx `QueryBuilder`/static queries |
| Payload `TaskConfig` jobs (`sync-mirror` schedule, `MIRROR_ITEM` with `concurrency.key`, `supersedes`) | core/jobs.ts (outside scope, but defines the contract) | tokio interval task + per-key supersede queue |
| `CollectionConfig`, `isBauherr(req.user)` access | collections.ts | drop; API-level authz |
| `zod` row parsing, `z.coerce` (pg bigint/numeric as string) | stores | sqlx typed rows |
| `node:crypto` sha256 | disclosure | `sha2` |
| `@bauherr/adapters`: `Forge`, `TicketSource`, `Backend`, `backendFor`, `GithubError`, `ForgeRateLimited`, `isForgeOutage`, `budgetOf`, `stageLabel`, types Ticket/PullRequest/Comment/Check/Release/CloseReason/NewPullRequest | everywhere | Rust adapter traits; need `ForgeRateLimited{reset_at}`, outage classification (5xx, network error, git transport regex `error: 5\d\d`, `HTTP 5\d\d`, `Could not resolve host`, `Connection (reset|timed out)`), per-connection budget registry |
| `inLockedRecord(payload, id, tx)` (row/advisory lock in tx), `Conn` | react-run, react-store | `SELECT ... FOR UPDATE` in sqlx transaction |
| JS `Date`, `toISOString().slice(11,16)` for HH:MM UTC | limits messages | chrono |
| Postgres FTS: `websearch_to_tsquery('simple')`, `plainto_tsquery('english'/'german')`, `numnode` | match/search | keep as raw SQL (needs `german`/`english` configs) |
| `ON CONFLICT ... IS DISTINCT FROM` row-value compare | store | keep |
| `Promise.all`, `findLastIndex`, regex `\p{L}` | misc | `regex` crate with Unicode classes |

Who calls whom (in-scope -> out-of-scope): `forge/write-session` -> `record/store.appendEvent`, `lib/adapters.backendFor`, `lib/connection.connectionInput`; `forge/relation-writes` -> `relations/{relate,forge-link,rules,store,types,proposal}`; `forge/stack` -> `lifecycle.fold`, `record/store.readEvents`; `mirror/react*` -> `engine.advance`, `effects.runEffects`, `lifecycle.{fold,next,foldOptions}`, `run/leases.releaseLive`, `intake/posted.questionPostedAt`, `deploy.{deploySince,deployOverdue,STAGING_*}`; `mirror/sync` -> `relations/sync.syncRelations`; `mirror/facts` -> `readiness/suggest`. Inbound: see 2.1/2.3/2.6 caller columns; `engine.ts` uses `isFixableRefusal`, `MergePending`, `stackBaseOf`, `stackedOnRecord`, `holdOfRecord`, `holdForRecordError`, `updatePullRequestBranch`.

## 7. Reduce candidates

| Candidate | Evidence | Conf. |
|---|---|---|
| `release_notes` and `product_releases` collection defs in mirror/collections.ts | not mirror data; owned by releases area (`core/releases/*`); no use inside mirror/forge | high (move, not delete) |
| `ticket_relations` def in mirror/collections.ts | written only by relations area | high (move) |
| Payload `admin.useAsTitle`, `access` blocks | UI-framework only | high |
| `mirror/row-values.ts` (3 one-liners) | used by store.ts + source-store.ts only | high (inline) |
| `forge/release-writes.ts` | three pass-throughs with only `assertActive`; no event, no mirror; sole caller releases/run.ts | medium (fold into release area, keep guard) |
| `linkSeries` vs `changeRelation` duplicated edge logic | both compute mine/other and `syncForgeLink`; `linkSeries` has no caller outside `openIssues` | medium |
| `openIssues` + `SeriesIssue.relations` | only test + (grep) no non-test external caller found; `openIssues` ext callers: none | medium (verify epic/split feature #624 not built; likely speculative) |
| `postQuestion` vs `commentOnTicket` | identical call shape; differ by marker idempotency | medium |
| `holdOfProduct` | single caller releases/run.ts | low |
| `connectionOfRecord`, `readLimits` exports | internal use only (readLimits used by tests) | low |
| `reactToRecords` export | only used inside react-run | low |
| `mirrorItemTask` `depsFor` param, `SyncDeps.afterStored` optionality | test seams | low |
| `ReadForge` 19-method Pick incl. `listTags, releaseByTag, listReleases, tagSha, getCommitDate, canWrite` | not used in mirror/forge scope; consumed by other areas (check readiness/release-facts) | low |
| `mirror_items` columns `assignees`, `author_trusted`, `author_is_bot`, `closes`, `url` | stored but not read in scope; readers in other areas must be checked before dropping | low |
| `gone_at` + reconcile "refresh on error -> setGone" | needed; but `clearGone` partially duplicates `upsertItem` setting `gone_at=NULL` | low |
| `lookback` 6 h re-poll | compensates forge `updated_at` lag; keep unless adapters poll becomes event-based | low |
| `stack.ts` | no test; engine only; keep (stacked PR feature) | - |
| Bun `no-comments.test.ts` | repo bans code comments; spec author notes: Rust port can add doc comments | - |

No code in scope is clearly dead: every export has a caller or test.

## 8. Tests that pin behaviour (apps/server/tests; `core/` unless noted)

- forge-writer.test.ts: observing Product -> no forge call/no event for any write; setStageLabel swaps stage label, keeps human labels, mirror updated; refuses PR item (`WrongItemKind`); disclosure line once at top; one status comment edited in place, unchanged body writes nothing; merge only expected head; draft marked ready first; closeIssue recorded in mirror; openPullRequest has disclosure and is mirrored, refuses PR item; openIssue disclosure on top + reference at end + mirrored; interrupted write finds existing issue (no second); "memory 1" vs "memory 12"; reviewPullRequest one comment, no approval, mirrored, refuses issue; failed call leaves `forge.write.failed` with reason and rethrows; never touches record of another Product.
- forge-labels.test.ts: `planStageLabels` add/remove/leave; no-op when already only stage label; `assertNamespaced` refusal; `disclosed` once; `hashBody` stable.
- forge-limits.test.ts: rate limit used up -> paused, no failure, resumes at reset; 5xx outage counts failed poll but holds forge work 2 min; low budget polls at most every 5 min (<20 %), normal polls every run; stores adapter budget per connection; merge waits out rate limit without failed run/question then merges; 5xx not a failed run; other errors still fail ship run.
- forge-reader.test.ts: read view exposes read methods, no write method.
- forge-held-effects.test.ts: question kept, not queued twice, sent once after hold; non-forge failures not queued; reopen survives outage; status comment deferred at once during hold with no forge call.
- merge-wiring, merge-transient, merge-refusals, pull-conflict: merge records sha; moved head -> failed ship run; unmirrored PR -> clear text; observing -> failed ship; 502 hiding a successful merge -> merged; "Merge already in progress" while open -> neither fail nor ask; draft marked ready; behind branch brought up to date and re-verified w/o question; conflict -> back to Build; moved head followed; unfixable refusal asked once, merges on "Check again"; `pull.conflicted` fold semantics + `pullConflicted` (once per patch, verify/ship only, status says conflict only when asked).
- mirror-sync.test.ts: first import in runs of <=50 items then marked imported; stored issue fields; second run changes nothing; upsert same row changes only `synced_at`; failing source stores error, keeps cursor, others continue; missing reader -> error; archived Workspace skipped.
- mirror-facts.test.ts: facts stored at first sync; AGENTS.md text, cut at line break with flag at 12 000; none when absent; `unknown` protection; read once a day = five forge calls per source, refreshed by reconcile; read failure keeps old facts + notes error + issues still sync; first-read failure stores none; sync error not overwritten by facts error.
- mirror-map.test.ts: `itemFromTicket/itemFromPull/commentRow/checkRow` mappings (null closedAt, optional check fields), `takeBatch` (short whole, cut at limit, no tie split, tie to end not truncated), `lookbackFrom`, `isDue`, `laterOf`, `errorText` cut.
- mirror-search.test.ts: ranking, body match, web-search syntax (quotes, exclusion, `or`), filters product/kind/state + workspace isolation, limit and fields, gone excluded; `similarItems` same product, excludes self/other product/other workspace/gone, unknown item and wordless title -> [], stopwords English+German ignored, needs two shared words >=4 letters with more shared ranked first, short words ignored, single long word matches.
- mirror-remove.test.ts: deleting source/Product mirror leaves no rows and no collateral.
- mirror-awaiting-checks.test.ts: only PRs linked to a live record; stop when ticket closed; listed while a check not completed or no row; closed PR not listed; late-appearing checks picked up.
- mirror-react.test.ts (DB) + react.test.ts (pure): reporter reply once after the question; observing Product writes nothing to forge; checks.finished once (passed/failed, required-check waiting, found by sweep, none when none required); ship.merged once; ticket.closed closed-on-forge once; no close for factory's own close; `reporterReplied`, `checksFinished` (skipped/neutral pass, head mismatch waits, no repeat), `pullMerged`, `issueClosed` (send-back protection), `issueReopened` (archived needs close written, closed-on-forge not when adopted PR closed), `react` (close wins, collects others), adopted reactions (`pull.adopted` on new head, `pullClosed`, merge by person at Verify).
- deploy.test.ts: `deployFinished` success/failed/pending/overdue/one-minute-before/failure-wins, `deploySince`, `commitChecksUrl`.
- adopted-flow.test.ts, requests-flow.test.ts, retro-flow.test.ts, deferred-flow.test.ts, deferred-replay.test.ts, effects.test.ts, status.test.ts (`renderStatus` deterministic text), review-text.test.ts, pull-description.test.ts, checks-live.test.ts (1-min sync, poll version raised on check change, no forge call on render), intake-facts.test.ts, run-source.test.ts, context-parts.test.ts, request-story.test.ts, request-comments.test.ts, reporter-remind.test.ts, runner-job.test.ts, alerts.test.ts, readiness-flow.test.ts, mcp-route.test.ts: integration consumers; harnesses mirror-harness.ts, relations-harness.ts, runner-harness.ts, intake-harness.ts, modules-harness.ts, ticket-scenario.ts.
- tests/forge-write-imports.test.ts: no file outside `core/forge/` may name `backendFor/GithubBackend/GitlabBackend/FakeBackend` except listed legacy readers (architecture rule: forge construction is centralized).
- tests/workspace-delete-purge(-coverage).test.ts, tests/schema-parity.test.ts: mirror tables in purge/parity lists.
- packages/adapters/test/mirror.test.ts + fake forge: adapter-side mirror/poll contract.

Port checklist: every bullet above must have a Rust test (the adapter fake forge is required to run most).

## 9. Gotchas and open questions

1. Write order: event `started` -> forge -> `done` -> mirror. Retry after a mirror failure re-calls the forge (not guarded except for hash/marker/reference/expectSha idempotency). Keep or make transactional? (forge calls cannot be.)
2. `ticket_sources` is 1:N per product in schema but code assumes "first source by id" (`loadProductRow`, `holdOfProduct`, `connectionOfRecord`). Decide: single repo per product in the new schema?
3. Record<->item link is by `(workspace, repo=source_repo, number=source_number | pr)`, not FK. New schema should add FKs; PR link is `records.pr`.
4. `mirror_items` unique key is `(workspace, repo, number)` but `source_id`/`product_id` are overwritten on conflict; one mirror row is shared if two sources/products point at the same repo.
5. `merge_check` string `"<head>@<base>"` + `conflict_sha` is an encoding of "mergeability known for this head+base"; port as two nullable columns (`head_sha`, `base_sha` checked) if desired; `conflicts = conflict_sha == head_sha`.
6. `updated_at` is used as a change signal (UI polling); only bumped on real change. Preserve (or replace with a monotonically increasing `version`).
7. `holdForError` bumps `connections.updated_at`, `saveBudget` deliberately does not.
8. Sync catch: rate-limit hold counts as `paused` and records no error; outage counts `failed` and records error even though a 2-min hold was set. Pinned by test.
9. In-process budget map lives in the adapters package (Map keyed by `String(connection)`); lost on restart; `saveBudget` runs after every source, even paused/failed.
10. `syncPulls` stops early on `imported && no changed` page but during first import walks pages until 50 stored or a short page; first import is "idle" only when issues and PRs report nothing fresh.
11. `takeBatch` assumes changes sorted ascending by `updatedAt`; cursor = `updatedAt` of the last reached change (string ISO compare via `Date.parse`).
12. `refreshItem` skips `syncMergeability` and facts; PR single refresh also calls `syncDeployChecks(number)` only.
13. `react` close precedence: `pullClosed`/`issueClosed` return only the first event and suppress all others; after `closed-on-forge|archived` only `issueReopened` runs.
14. `reactLocked` returns derived events even when it released stale verify runs; `advance` then runs outside the lock; failures in `advance` leave events appended.
15. `similarItems` stopword filter depends on Postgres `english` and `german` text-search configs both dropping the word; Rust port must keep SQL FTS (no in-app tokenizer parity possible).
16. `findIssueByReference` matches on mirror (not forge): an issue not yet synced and created twice by a crash loop is possible only if the mirror write failed after creation.
17. `statusComment` flow uses `records.status_comment_*` (record-level), while the comment itself is also upserted in `mirror_comments`.
18. DISCLOSURE detection in `isFactory` uses `trimStart().startsWith`, while `disclosed` strips only an exact leading match after `trim`.
19. Open: is `openIssues` series + relation epic (#624 split tickets) built? Evidence: no non-test caller; keep only if issue #624 is ported.
20. Open: Do GitLab `ForgeRateLimited/GithubError(405 'merge already in progress')` mappings need a Rust-side error enum with `status`? `settleMerge` only recognizes GithubError; GitLab merge-train transient errors are unhandled.
21. Open: is the Payload multi-tenant `workspace_id` column index (workspace, repo, number) plus `workspace_id` on comments/checks needed in the new schema, or derive via item?
