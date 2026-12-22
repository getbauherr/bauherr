# Spec: readiness + record + relations

Scope: `apps/server/src/core/{readiness,record,relations}` (2249 lines, 33 files). All paths below relative to `apps/server/` unless noted. Line refs are to the TS source.

## 1. Purpose and inventory

- **record**: the versioned ticket record (JSON in `records.data`), its zod schema, write guards (field whitelist, criteria rules, optimistic version), projection columns (`stage`, `waiting_on`, `rank`, `card`, `parked`) and the append-only `events` log.
- **relations**: typed edges between mirrored forge issues (`ticket_relations`), rule checks (loop, single parent), two-way sync with the forge, blocker/part/epic derivation.
- **readiness**: per-Product "is the repo ready for the factory" checklist (15 checks), facts loading, daily forge refresh, "make it a ticket" for a gap, not-started-checks detection, held-up time figure.

| File | Lines | Role |
|---|---|---|
| readiness/checks.ts | 228 | check ids, types (Finding/Fix/Change/ReadinessFacts), 8 pure check fns, `evaluate`, `describeChange` |
| readiness/release-checks.ts | 160 | 7 release checks, `RELEASE_CHECK_IDS`, `releaseBlocked` |
| readiness/release-facts.ts | 160 | read workflow YAML + deployments + tags via ReadForge, semver helpers, persist `ticket_sources.release_facts` |
| readiness/load.ts | 107 | SQL -> `ReadinessFacts` (`loadFacts`) |
| readiness/view.ts | 53 | `readiness` view, `findingOf`, `releaseStateOf`, `releaseBlockedOf` |
| readiness/refresh.ts | 45 | `refreshReadiness`: per-source forge read + save last check |
| readiness/job.ts | 16 | Payload task `check-readiness` |
| readiness/last-check.ts | 23 | `instance_state` `readiness-check:<source>` save/load |
| readiness/suggest.ts | 52 | risk-area suggestions from repo tree; `instance_state` `risk-suggestions:<source>` |
| readiness/ticket.ts | 55 | `openReadinessTicket` (advisory lock, forge issue, state key) |
| readiness/tickets.ts | 55 | `openedTickets`, `openTicketOf`, `readinessReference`, `productOfRecord`, key `readiness-tickets:<product>` |
| readiness/not-started.ts | 101 | SQL detection "checks never started on PR in Verify", cause + text, `recentPulls` |
| readiness/held-up.ts | 36 | held-up seconds from time split |
| readiness/fix.ts | 30 | `checkIdOf`, `settingData`, `proposedChange` (Apply-setting action) |
| readiness/errors.ts | 8 | `ReadinessError`, `ReadinessInvalid`, `NotAllowedToChangeReadiness` |
| record/schema.ts | 195 | zod record schema + constants + `emptyRecord`, `briefReady` |
| record/store.ts | 226 | SQL CRUD for records/events, optimistic `patchRecord` |
| record/guard.ts | 70 | `checkWrites`, `checkPatch`, `carryOverVerdicts` |
| record/state-table.ts | 22 | `stateTableProblems` brief validation |
| record/diff.ts | 19 | `diffLines`, `driftOf` (UI) |
| record/drop.ts | 16 | `dropCriteria` |
| record/findings.ts | 7 | `mergeFindings` |
| record/errors.ts | 15 | 8 `RecordError` subclasses |
| relations/types.ts | 59 | `RELATION_TYPES` registry, `RelationRefused`, `typeOf` |
| relations/rules.ts | 47 | `checkRelation` (self, dup, single parent, loop), `normalised` |
| relations/store.ts | 91 | SQL on `ticket_relations`/`mirror_items` |
| relations/relate.ts | 43 | `checkNewRelation`/`addRelation`/`removeRelation` |
| relations/sync.ts | 39 | forge -> store edge reconciliation (`syncRelations`, `forgeNumbers`) |
| relations/forge-link.ts | 38 | store -> forge write with 5xx retry (`syncForgeLink`) |
| relations/forge-ops.ts | 10 | `forgeAdd`/`forgeRemove` field dispatch |
| relations/proposal.ts | 58 | Brief-proposed relations validation (`refusedRelations`), `edgeOf` |
| relations/keep.ts | 38 | `createKept`: write approved Brief relations; records refusals as events |
| relations/blockers.ts | 52 | `blockersOf`, `blockedByRecord` |
| relations/parts.ts | 75 | `partsOf`, `unfinishedParts`, `waitingEpicsOf` |

## 2. Public surface (used by other areas)

### 2.1 record (used by ~80 files; nearly every core module)

All store fns take `Conn` = `{db:{drizzle:{execute}}}` (a pool OR a transaction handle; see conn.ts `inLockedRecord` = `SELECT id FROM records WHERE id=$1 FOR UPDATE` in a tx, `inLockedProduct` same on products). Port: `&mut PgConnection`/`impl Executor` or a `Tx`.

| Fn | Behaviour | Tables |
|---|---|---|
| `readRecord(conn,id) -> StoredRecord` | SELECT id, workspace_id, version, stage, waiting_on, rank, card, parked, data; parse `data` with `recordSchema`; throws `RecordNotFound` (`Record {id} does not exist: check the id.`) / `CorruptRecord` (`Record {id} does not parse at {path}: repair the stored data.`, first issue only) | records |
| `createRecord(conn,{workspace,product,source,type}) -> StoredRecord` | INSERT stage `'intake'`, waiting_on `'agents'`, rank 0, version 1, data=`emptyRecord(source,type)`; `ON CONFLICT (workspace_id,source_forge,source_repo,source_number) DO NOTHING`; if conflict, SELECT existing id. Idempotent, safe under concurrency | records |
| `patchRecord(conn,id,{expectedVersion,writes,patch,by}) -> newVersion` | see 3.1 | records |
| `setProjection(conn,id,{stage,waitingOn})` | UPDATE stage, waiting_on, updated_at; validates enums; `RecordNotFound` if no row; does NOT bump `version` | records |
| `setCard(conn,id,card\|null)` | UPDATE card jsonb (validated by `cardSchema`) | records |
| `setParked(conn,id,reason\|null)` | UPDATE parked text | records |
| `setRank(conn,id,rank:number)` | UPDATE rank (any number, zod `number`) | records |
| `appendEvent(conn,recordId,{type,data,actor,actorId?}) -> StoredEvent` | validates via `parseEvent` (events.ts, other area) + `ACTORS`; INSERT ... SELECT workspace_id FROM records; if type is `build.submitted` or `pull.adopted` also `UPDATE records SET pr = data.pr`. RecordNotFound if no record | events, records.pr |
| `readEvents(conn,recordId) -> StoredEvent[]` | ORDER BY id; each row re-parsed via `parseEvent` (corrupt -> throws) | events |
| `dropCriteria(tx,recordId,ids,note)` | read, remove criteria with ids, append `{id,text,note}` to `dropped`, `patchRecord` with `writes:['criteria','dropped']`, `by={stage:'brief',runId:'owner'}`. Called from decide.ts inside a locked record | records |
| `mergeFindings(record, reported)` | replace by id, then append new; used by modules review+verify | pure |
| `stateTableProblems(rows)` | see 3.2; used by brief module | pure |
| `diffLines(src)`, `driftOf(shape,outline)` | UI-only (ChatTabBody.tsx) | pure |
| `recordSchema`, `briefReady`, `emptyRecord`, `RECORD_FIELDS`, constants (`TYPES`, `CRITERION_STATUSES`, `RELATION_KINDS`, `STATE_OUTCOMES`, `PREVIEW_MAX`, `SHAPE_MAX`, `OUTLINE_MAX`), types | see section 4 | pure |
| `cardSchema`, `WAITING_ON`, `StoredRecord`, `StoredEvent`, `NewEvent`, `PatchInput` | used by views/rows.ts, views/stats.ts | - |
| errors: `RecordNotFound, CorruptRecord, VersionConflict, FieldNotWritable, InvalidPatch, StatusChangeNotAllowed, ProofRequired, CriteriaEditNotAllowed` | callers match by class (refine/turn.ts, run/leases.ts, submit.ts, views/ticket.ts). Port: one `RecordError` enum with same messages | - |

### 2.2 relations

| Fn | Behaviour | Tables |
|---|---|---|
| `RELATION_TYPES`, `typeOf(key,types?)`, `RelationRefused` | registry (3.3). `typeOf` unknown -> `Unknown relation type "{key}": use one of blocks, part-of, relates-to.` | - |
| `checkRelation(edge,type,existing,label) -> 'new'\|'present'`, `normalised` | pure rules (3.3) | - |
| `checkNewRelation(payload,workspace,edge,types?)` / `addRelation` / `removeRelation` | used by forge/relation-writes.ts, forge/writer.ts, UI relation-actions.ts, effects.ts. check: normalise, load edges of type in workspace, load item facts, both ends must be in workspace (`Ticket {id} is not in this Workspace.`), then `checkRelation`. add = check + `insertEdge` (ON CONFLICT DO NOTHING). remove = `deleteEdge` (no check) | ticket_relations, mirror_items |
| `syncRelations(payload,{workspace,repo},item,ticket,types?)` | called from mirror/sync.ts per synced issue; reconciles forge-owned fields (3.3) | ticket_relations, mirror_items |
| `forgeNumbers(ticket,type)` | ticket.parent / ticket.blockedBy -> positive ints | pure |
| `syncForgeLink(tickets,type,link,change)` | store->forge write, idempotent, 5xx retry (3.3) | forge calls |
| `refusedRelations(tx,recordId,relations) -> Problem[]` | Brief submit validation (brief/module.ts) | records, mirror_items, ticket_relations |
| `edgeOf(kind,self,other)` | `blocked-by` -> `{from:other,to:self,type:'blocks'}`; `part-of` -> `{from:self,to:other,type:'part-of'}` | pure |
| `createKept(deps,recordId,relations)` | engine.ts + decide.ts, after Brief approval | forge writer, events |
| `blockersOf(payload,stored) -> Blocker[]`, `blockedByRecord(...) -> recordId[]` | engine.ts (gating Build, auto-start) | see 3.3 |
| `partsOf`, `unfinishedParts`, `waitingEpicsOf` | views/run.ts, releases/version.ts, run/context.ts, views/ticket-relations.ts, run/pack.ts, views/relations.ts; result-gate.ts, decide.ts, engine.ts | |
| store: `itemFacts`, `itemsByNumber`, `insertEdge`, `deleteEdge`, `edgesOfItem`, `loadEdges`, `openBlockers`, `isBlocked` | forge/relation-writes.ts, forge/writer.ts; tests | ticket_relations, mirror_items |

### 2.3 readiness

| Fn | Used by | Behaviour |
|---|---|---|
| `readiness(payload,{workspace,product,now}) -> ReadinessView\|null` | settings/products/[id]/page.tsx | loadFacts -> evaluate -> attach open-ticket info; null when product not in workspace |
| `ReadinessView` | ReadinessSection.tsx, ReleasesSection.tsx | `{checkedAt, repo, items:(Finding&{ticket:{number,recordId}\|null})[], gaps, heldUp, release:{mode,blocked,offered}}` |
| `refreshReadiness(payload,{reader,now},only\|null) -> {checked,errors[]}` | job.ts, product settings action "check now", tests | 3.4 |
| `readinessTask(schedule)` | jobs/index.ts | slug `check-readiness`, retries 0, concurrency key `'check-readiness'`, schedule `0 0 8 * * *` (daily 08:00, 6-field cron); returns `{checked, failed}` |
| `openReadinessTicket(payload,who,{product,check,now},forge) -> issueNumber` | products/[id]/actions.ts | 3.4 |
| `checkIdOf`, `settingData`, `proposedChange` | products/[id]/actions.ts | "Apply" gap fix: validate id, re-evaluate and return the proposed `Change`, compute product update data |
| `describeChange` | ReadinessSection.tsx | text of a Change |
| `loadFacts(payload,f) -> {facts,checkedAt,repo}\|null`, `evaluate(facts)` , `releaseStateOf(mode,findings)` | releases/ready.ts, releases/run.ts (release gate: blocked if any release check != ready) | |
| `releaseBlockedOf(payload,f)` | tests only (readiness-release.test.ts) | |
| `RELEASE_CHECK_IDS` | ReleasesSection.tsx | 7 ids |
| `loadNotStarted(payload,{workspace,now,product?,recordId?}) -> NotStarted[]` | views/ticket.ts, views/holds.ts (hold strip, ticket page) | 3.5 |
| `openedTickets`, `openTicketOf`, `readinessReference`, `productOfRecord` | intake/candidates.ts (bot-opened readiness issue enters without Intake), views/ticket.ts | |
| `saveSuggestions(payload,sourceId,sets\|null)`, `suggestRiskAreas(paths)` | mirror/facts.ts (`refreshFacts`) | |
| `loadLastCheck`, `LastCheck` | releases/view.ts, ReleasesCheck.tsx | |
| `highestVersion, sortVersions, isVersion, isRelease, releasesOnly, versionInputOf, workflowOf` | releases/state.ts, releases/version.ts, releases/view.ts | semver + workflow parsing shared with releases area |
| `heldUp(times)` | tests; `loadHeldUp` inside `readiness` | 3.5 |

External calls from readiness: forge via `ReadForge` (`listFiles(repo,branch)->{paths}`, `getFile(repo,path,branch)->{content}`, `latestDeployment(repo,'staging')->{url,sha}`, `commitEndpoint(repo,{url,sha})->bool`, `listReleases(repo)->[{tag}]`, `listTags(repo)->string[]`, `getRepository(repo)->{defaultBranch}`, `canWrite(repo)->bool`) and `ForgeWriter.openIssue({workspace,product},{title,body,reference})->{number}`. Also `refreshFacts` (mirror/facts) and `refreshReleaseState` (releases/state), `holdOf(payload,connection,now)` (forge/limits). No LLM calls in scope. relations: `TicketSource` adapter (`get`, `addBlockedBy`, `removeBlockedBy`, `addSubTicket`, `removeSubTicket`) and `ForgeWriter.addRelation(recordId, edge)`.

## 3. State machines and invariants

### 3.1 Record patch (optimistic concurrency + guards)

`patchRecord` order (store.ts:128):
1. `checkWrites(patch, writes)`: every key of `patch` must be in `writes` else `FieldNotWritable` (`Field X is not in the writes of this patch: list it in writes, or leave it out of the patch.`). Extra names in `writes` without a key are fine.
2. `readRecord`; `version != expectedVersion` -> `VersionConflict` (`Record {id} is at version {v}, not {e}: read it again.`).
3. If `by.stage==='brief'` and patch has `criteria`: `carryOverVerdicts(current.criteria, patch.criteria)`.
4. Merge `{...current, ...carried}` (shallow, whole-field replace) and `recordSchema.safeParse`; fail -> `InvalidPatch` (`The patch makes record {id} invalid at {path}: fix that field.`).
5. `checkPatch(current, merged, by)`: only when `JSON.stringify(current.criteria) != JSON.stringify(next.criteria)` run `checkCriteria`.
6. `UPDATE records SET data=$, version=version+1, updated_at=now() WHERE id=$ AND version=$expected RETURNING version`; no row -> `VersionConflict` (`... changed since version {e}: read it again.`). Returns new version. Exactly one of two concurrent patches wins (test).

Note: `setProjection/setCard/setParked/setRank/appendEvent` never touch `version`. `version` guards only `data`.

`checkCriteria(before, after, by)`:
- structural = lengths differ OR any index i where `[id,text,verify]` JSON differs (compare by position). If structural and `by.stage !== 'brief'` -> `CriteriaEditNotAllowed` (`Criteria are added or reworded in stage {stage}: only the brief stage edits them; record a finding instead.`).
- for each `after` criterion: `checkStatus(findBefore(...))`. `findBefore`: brief stage matches by wording `[text,verify]`; other stages match by `id`. `was = before?.status ?? 'open'`.
- `checkStatus`: if `after.status === was` ok. Else if `by.stage !== 'verify'` -> `StatusChangeNotAllowed` (`Criterion {id} changes status in stage {stage}: only a verify run records criterion status; leave status as it is.`). Else if status in {met, partial} and `proof.length===0` -> `ProofRequired` (`Criterion {id} cannot become {status} without proof: add at least one proof id in the same patch.`). `missing`, `waived`, `open` need no proof.
- `carryOverVerdicts` (brief only): for each new criterion with `status==='open' && proof.length===0` whose wording `[text,verify]` equals an old one, copy old `status`+`proof`. New/reworded -> stays open. A brief that sets a non-open status on a new criterion is refused by `checkStatus` (matched-by-wording finds nothing, was='open').
- `dropCriteria` uses `by.stage='brief'` with matching wording so verdicts of the rest are kept.

`PatchBy = {stage: Stage, runId: string}` (runId unused in the guard; `'owner'` literal used by drop). `Stage` from events.ts (other area): values include intake, brief, build, review, verify, ship, done (inferred from usage; confirm in events.ts).

### 3.2 Record validity (schema.ts) - every limit is load-bearing

- `v` literal 1. `type` in `bug|change|question|chore`; stored `'feature'` is preprocessed to `'change'` (legacy-compat).
- `goal` trim, max 300 (blank allowed for empty record; `briefReady` requires non-empty). `handoff` max 1200.
- `source`: `{forge:'github'|'gitlab', repo:trim min1, number:int>0, reporter:trim min1, reporterRole?:'bauherr'|'product-owner', external:bool, backlog:bool, adopted?:{pr:int>0}, readiness?:string min1 (check id), alert?:string min1}`.
- `criteria` max 7. criterion `{id:/^c[1-9][0-9]*$/, text:1..160 (trimmed), verify:{kind:test|command|screenshot|manual, how:1..200}, status:open|met|partial|missing|waived, proof:string[] (each trimmed min1)}`.
- `dropped` max 7 default [] `{id (c-id), text 1..160, note trim max 1000}`. `constraints` max 7 of 1..200 default []. `outOfScope` max 5 of 1..160. `visible` default false.
- `risk`: null or `{door:'one-way'|'two-way', areas: string[] max 5, rollback 1..200}`.
- `decisions` max 12; decision `{id:/^d[1-9][0-9]*$/, question 1..200, options 2..4 of {id min1, label 1..80, preview? 1..600}, recommended, answer?, text? 1..300, part? 1..20, why? 1..300, by? 'owner'|'factory', at? ISO datetime}`. Refine: `recommended` is an option id; `answer` is option id or `OWN_ANSWER`=`'own-answer'`; `text` present iff `answer==='own-answer'`; `answer`,`by`,`at` all given or all absent.
- `plan.steps` max 7 of 1..160. `relations` max 5 default [] `{type:'blocked-by'|'part-of', ticket:int>0, reason 1..160}`.
- `shape`, `flow` trim max 2000 default ''. `stateTable` max 28 default [] rows `{step 1..80, outcome: done|failed|retried|given-up, test 1..160}`.
- `findings` max 20 `{id:/^f[1-9][0-9]*$/, axis:spec|standards|security, text 1..300, evidence:{kind:test|repro, pointer 1..200}, status:open|fixing|fixed|invalid, followUp?:bool}`.
- `result`: null or `{changes: max5 {text 1..160, tag:visible|behaviour|internal}, walkthrough max5, notVerified max5 (1..160), outline: trim max 3000 nullable default null, cost:{usd>=0, runs int>=0, minutes int>=0}}`.
- unique ids within criteria, decisions, findings (`duplicate id X`).
- `briefReady`: goal non-empty, criteria >= 3 (so 3..7), risk non-null.
- `RECORD_FIELDS` = the 19 top-level keys of `shape` (test "names every top-level field").
- `emptyRecord(source,type)`: v1, goal '', all arrays empty, risk null, plan `{steps:[]}`, shape/flow/handoff '', result null, visible false.
- String schemas are `.trim()`: stored values are the trimmed form (parse output is persisted). Port must trim on write, not only validate.

`stateTableProblems(rows)` -> `Problem{path,message}` list, prefix `State table: `: per distinct `step`, every outcome of `done,failed,retried,given-up` needs a row (`step "X" has no row for a, b: add one row each.`, path `stateTable`); each `test` string may serve exactly one row (`"T" serves two rows: name one test per row.`, path `stateTable.{i}.test`, reported on 2nd and later occurrences).

`diff.ts`: `diffLines`: split `\n`, drop blank lines (trim==''), first char `+`/`-` => mark and `slice(1)`, else mark `' '` with whole line. `keyOf = mark + text.trim()`. `driftOf(shape,outline)`: each outline line gets `inPlan = mark===' ' || set(keys of shape).has(key)`.

### 3.3 Relations

Registry (`RELATION_TYPES`, order matters for `typeOf` message):

| key | forward | inverse | directed | blocksWork | loopsAllowed | singleParent | forge |
|---|---|---|---|---|---|---|---|
| blocks | blocks | is blocked by | true | true | false | false | field `blockedBy`, ticketIs `to` |
| part-of | is part of | has part | true | false | false | true | field `parent`, ticketIs `from` |
| relates-to | relates to | relates to | false | false | true | false | none (factory only) |

Edge = `{from,to,type}` over `mirror_items.id`. Direction: `blocks`: from=blocker, to=blocked. `part-of`: from=child, to=parent. Undirected types are normalised so `from < to`.

`checkRelation(edge,type,existing,label)` order:
1. `edge.from===edge.to` -> refused `{label} cannot {forward} itself.`
2. same type edges: exact (from,to) exists -> return `'present'` (idempotent).
3. `singleParent` and another same-type edge with same `from` -> `{label(from)} already {forward} {label(parent.to)}: remove that first, a ticket has one parent.`
4. unless `loopsAllowed`: BFS path from `edge.to` to `edge.from` over same-type edges (directed from->to) -> `That would close a loop of "{forward}": #a {forward} #b {forward} ...` (names = `[edge.from, ...path]` mapped via label; label `#{number}` else `#{id}`).
5. `'new'`.
Check order puts duplicate before single-parent: re-adding the same parent is `present`, a different parent is refused.

`checkNewRelation`: workspace check on both items (via `mirror_items.workspace_id`), uses only edges of the same type in the workspace. `addRelation` insert is `ON CONFLICT (from_item_id,to_item_id,type) DO NOTHING`.

`syncRelations` (forge -> store, per issue `item`, per type with `forge`): `others = itemsByNumber(workspace, repo, forgeNumbers(ticket,type))` (only mirrored kind=`issue` items of same repo; forge numbers not mirrored are ignored); wanted edges: ticketIs `to` -> `{from:other,to:item}`, `from` -> `{from:item,to:other}`; current = stored edges of that type where `edge[ticketIs]===item`; delete current not wanted, insert wanted not current. `relates-to` untouched (survives sync; test). Sync is authoritative for forge-backed types: a store-only edge of `blocks`/`part-of` touching the item is deleted on next sync unless the forge has it.

`syncForgeLink(tickets,type,link{field,mine,other},change)`: read forge ticket `tickets.get(String(mine))`; if already in wanted state return. Up to 2 attempts of `forgeAdd`/`forgeRemove` (`parent`: `addSubTicket(other, ticket)` / `removeSubTicket(other,ticket)`; `blockedBy`: `addBlockedBy(ticket, other)` / `removeBlockedBy(ticket, other)`). On `GithubError` with `status>=500`: re-read; if now in wanted state return OK; on 2nd failure throw `ForgeUnavailable` (extends `WriteError`): `GitHub did not take the link (error {status}) twice. Nothing was saved; try again in a minute.` Non-5xx or non-GithubError errors rethrown unchanged. Order in callers (relation-writes.ts, other area): forge first, then store (message "Nothing was saved").

`proposal.refusedRelations(tx,recordId,relations)`: Brief-submit validator. Loads self issue number from `records.data.source.number`, resolves item ids for `[self, ...relation.ticket]` (mirror_items kind=issue in same workspace+repo; relation targets not mirrored are skipped silently = no problem reported), if self not mirrored returns `[]`. Loads ALL `ticket_relations` of the workspace (all types - note: checkRelation filters by type) and replays proposals sequentially onto an in-memory edge list (`edges.push` when 'new'), so two proposals in one Brief see each other (loop/two-parent between them). Errors -> `Problem{path:'relations.{i}.ticket', message:'#{ticket}: {msg} Fix or drop this relation.'}`. Other errors rethrown.

`keep.createKept(deps,recordId,relations)`: no-op without `deps.forge` or empty list. Reads record, `itemsByNumber(workspace,repo,[self, ...tickets])`; for each relation, if either not mirrored throw `TargetNotFound` (`#{t} and #{n} must both be mirrored: sync the repository first.`), else `writer.addRelation(recordId, edgeOf(...))`. Per-relation try/catch: errors that are instances of `RelationRefused | ProductObserving | TargetNotFound | WrongItemKind` are appended as event `forge.write.failed` `{kind:'relation-add', target:{repo,number}, reason: message.trim() || name}` actor `factory`; other errors are swallowed too (recordRefusal returns without rethrow when not in REFUSALS => unknown errors are silently lost - see gotchas). Loop continues after each failure. Re-filing a series is idempotent (test).

`blockersOf(payload,stored) -> Blocker[]{number,state}`: blockers = edges `r.to_item_id = me.id` with `r.type IN (types where blocksWork)` (only `blocks`), me = the mirror issue of this record (kind issue, same workspace+repo+number). For each blocker issue: if it has a record: state via `fold(readEvents)`: `merged || stage==='done'` => not a blocker (null); else `closed===null` => `'open'`; `closed==='discarded'` => `'discarded'`; else `'closed'`. If no record: `open && gone_at null` => `'open'`, else not a blocker. Ordered by blocker number. Note: gone/closed blockers WITH a record count as `'closed'`/`'discarded'` (lifecycle.ts decides what these mean; blocks build until...). Check `lifecycle.ts` Blocker rule in the lifecycle spec.

`blockedByRecord(payload,stored) -> recordId[]`: records that THIS ticket blocks (edge `from_item_id = me`) whose record is `stage='build' AND waiting_on='nobody'` (parked waiting for the blocker). Engine uses it to auto-start Build when the blocker merges (test blocked-flow).

`parts.partsOf(conn,recordId) -> Part[]`: children = `part-of` edges with `to_item_id` = this record's mirror issue; child `gone_at IS NULL`; left join child record. `open = state='open'`. `finished`: no record -> `!open`; record -> `fold(readEvents).stage==='done' || closed !== null`. Ordered by child number. `unfinishedParts` = numbers of unfinished (a closed part counts as finished; test epic-parts). `waitingEpicsOf(recordId)`: parent records (via this record's `part-of` edge where from=me) with `stage='ship' AND waiting_on='nobody'` -> ids (engine re-evaluates the epic when a part finishes).

`fold`, `Blocker`, `readEvents` semantics belong to lifecycle/fold areas.

### 3.4 Readiness

Statuses `ready|gap|unknown|note`. Finding `{id,status,title,detail,fix}`; Fix = `setting{label,change}` | `ticket{label,title,ask}` | `link{label,href}`. Change = `{setting:'required-checks',names[]}` | `{setting:'risk-areas',sets:[{name,paths[]}]}`.

`evaluate(facts)` order (screen order, test pins "never lists a check twice"): required-checks, ci-runs, risk-areas, agents-file, issue-forms, sessions (omitted when `executor!=='session'`), branch-protection, checks-not-started, then `releaseChecks` (empty when `releaseMode==='direct'`).

Check rules (exact strings; port them verbatim, UI shows them and tests pin some):

| id | logic |
|---|---|
| required-checks | `seen` = sorted unique check names over `pulls`. If no requiredChecks: gap `No required checks`, detail `The factory merges as soon as Verify passes, without waiting for CI.` + (seen nonempty ? ` The repository runs {n} on pull requests: {list}.`) , fix setting `Require these {n}` (names=seen) or null if seen empty. Else if no pulls: unknown `Required checks not compared yet` / `No pull request is mirrored yet.` Else missing = required not in seen; none -> ready `required checks that ran ({n})`; else gap `Required check {list} has not run`, detail `It ran on none of the last 10 pull requests, so Verify may wait for it forever.`, fix = requiring(seen) |
| ci-runs | no pulls -> unknown `CI not compared yet`; any check seen -> ready `CI runs on pull requests`; else gap `No CI on pull requests`, detail `No check ran on any of the last {pulls.length} pull requests.`, fix ticket `Make it a ticket` title `Run CI on pull requests` ask `Add a workflow that builds the project and runs its tests and lint on every pull request.` |
| risk-areas | riskAreas nonempty -> ready `risk areas ({n})`; else gap `No risk areas`, detail `Every Brief without another reason is approved by the rule.` (+ ` Suggested from the repository: name (p1, p2), ....` when suggestions) ; fix = setting `Review areas` {risk-areas, sets} or link `Set risk areas` href `#gates` |
| agents-file | repo facts null -> unknown `AGENTS.md not read yet` / `The repository facts are not read yet.`; no file -> gap `No AGENTS.md` (`Agents learn the build and test commands from scratch on every run.`); file text present and `!namesTestCommand` -> gap `AGENTS.md names no test command` (`Agents have to find out how to run the tests on every run.`); else ready `AGENTS.md with a test command`. Fix ticket title `Add an AGENTS.md with the build and test commands` |
| issue-forms | null -> unknown `Issue forms not read yet`; count>0 ready `issue forms ({n})`; else gap `No issue forms`, ticket `Add issue forms for bugs and changes` |
| sessions | executor must be `'session'`; missing = roles of [builder, reviewer, verifier] not in rolesSeen (seen in last 24 h); none missing ready `a builder, reviewer and verifier session seen today`; else gap `No {a, b} session seen today`, `Runs of that role wait until one connects.`, link `Connect a session` `/settings/api-key` |
| branch-protection | `yes` ready `branch protection on`; `no` status **note** `Branch protection is off` (`Shown for information: the factory does not change it.`); else unknown `Branch protection unknown` |
| checks-not-started | no waiting -> ready `no ticket waits for checks that have not started`; else gap `Checks have not started`, `A ticket has`/`{n} tickets have` + ` waited up to {first.waitedMinutes<120 ? 'N min' : floor(N/60)+' h'} for checks that have not started.`, link `Why` `/tickets/{first.recordId}` (first = oldest wait) |

`namesTestCommand(text)`: scan lines; a line whose trimStart starts with three backticks toggles `fenced` (and is skipped); true when a non-fence line matches `/`[^`\n]*test[^`\n]*`/i` or (fenced && `/test/i`).

Release checks (releaseMode `factory` only; null `release` facts -> all 7 `unknown` with titles `Staging deploy not read yet`, `Staging address not read yet`, `Production deploy not read yet`, `Version input not read yet`, `Version endpoint not read yet`, `Last version not read yet`, `Rights not read yet`, detail `The release facts are not read yet. The daily check reads them.`). Order and ids: release-staging-deploy, release-staging-address, release-production-deploy, release-version-input, release-commit-endpoint, release-last-version, release-rights. Each is ready or gap(ticket) except version-input (unknown when no production workflow) and commit-endpoint (unknown when `commitEndpoint===null`). Ticket titles: `Deploy staging on every merge to the default branch`, `Report the staging address from the staging deployment`, `Add a production deploy the factory can start`, `Let the production deploy take a version`, `Show the running commit at /api/health`, `Tag the first version`, `Give the factory write access`. Full gap/ready title/detail/ask texts are in release-checks.ts:37-139; copy verbatim (they are in the English UI). `releaseBlocked(findings)` = any release-check finding with status != ready (unknown blocks). `releaseStateOf(mode,findings)`: `blocked = mode==='factory' && releaseBlocked`, `offered = mode==='factory' && !blocked`. `releaseBlockedOf` returns `true` when product not found.

Facts loading (`loadFacts`, `load.ts`) - exact queries are the spec:
- product: `products(required_checks text comma list, risk_areas text[], executor, release_mode)` where id and workspace_id. `required_checks` split on `,`, trimmed, deduped, blanks dropped. `executor`: `'runner'` else `'session'`. `release_mode`: `'direct'` else `'factory'`. Not found -> null.
- source: first `ticket_sources` row of the product by id (`LIMIT 1`): `repo, branch_protected('yes'|'no'|'unknown'), has_agents_file, agents_file, issue_form_count, facts_at, release_facts jsonb` + `instance_state['risk-suggestions:<sourceId>']`. `repository` facts = null when `facts_at` null or `has_agents_file` null; `issue_form_count` default 0; `branch_protected` default `'unknown'`.
- `pulls` = `recentPulls(product)`: last 10 (`RECENT_PULLS`) `mirror_items` of kind `pr`, `gone_at IS NULL`, ordered `forge_created_at DESC NULLS LAST, id DESC`, each with distinct names of its `mirror_checks`.
- `rolesSeen`: DISTINCT `agent_sessions.role` for workspace with `last_seen_at >= now-24h` (DAY_MS 86_400_000).
- `waiting` = `loadNotStarted(workspace, product)`.

`refreshReadiness(payload, deps{reader(source),now()}, only|null)`: sources = `liveSources()` (mirror/source-store), filtered by `only {workspace,product}`. For each: if `only===null` and `holdOf(connection, now)` truthy -> skip (forge rate-limit hold; skipped sources are not counted and no last-check is written); with `only` (manual) hold is ignored. `checkSource`: `reader = deps.reader(source)`; `refreshFacts` (mirror/facts: writes branch protection, AGENTS.md, issue forms, risk suggestions, `facts_at`) - returns error text or null; if error return it (release facts NOT refreshed); then `refreshReleaseFacts` (writes `ticket_sources.release_facts`), then `refreshReleaseState` (releases/state). Any exception -> `errorText(error)`. Always `saveLastCheck(source.id,{at: now-before-check, error})`. `checked++` on success else `errors.push('{repo}: {error}')`. Sequential, no parallelism. Old facts stay on failure (test: "keeps the old facts and reports the error").

`readReleaseFacts(repo, forge)`: `getRepository` -> defaultBranch; `listFiles(repo, branch)` filter `^(\.github\/workflows\/[^/]+\.ya?ml|\.gitlab-ci\.yml)$`; read each, parse (a file that throws is skipped); `staging` = first workflow with `stagingOnDefault`; `production` = first workflow whose environments include `'production'`; `versionInput = versionInputOf(production.inputs)`; staging address = `latestDeployment(repo,'staging').url`, `commitEndpoint` = forge probe only if deployment and url exist else null; `lastVersion = highestVersion(tags + release tags)`; `canWrite`.
Workflow parse rules (`workflowOf`): `yaml.parseAllDocuments` (multi-doc); inputs = keys of `on.workflow_dispatch.inputs` and `spec.inputs` and each env-job's `variables`; each job (`document.jobs ?? document` i.e. GitHub `jobs:` map OR GitLab top-level jobs) with `environment` (string or `{name}`) contributes env name; `stagingOnDefault` when a job env is `staging` and (GitHub) `pushesToDefault(on, branch)` / (GitLab, no `jobs` key) `jobRunsOnDefault`. `pushesToDefault`: `on` string/array contains `push`; map has `push`; `branches` (if present) must match (`pattern === branch || '*' || '**'` exactly, no glob engine); `branches-ignore` must not match. `jobRunsOnDefault`: if `rules` array any rule with `when` not `never|manual` and (`if` absent or `if` string includes branch name or `CI_DEFAULT_BRANCH`); else `when==='manual'` false; else `only` undefined true, else refs include `branches` or match branch. `VERSION_INPUTS = version, tag, sha, ref, release_version, version_tag, commit_sha` (lowercased exact match; `force_refresh` is NOT one).
Semver: `SEMVER = ^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$`; sort descending by major/minor/patch, then release (no prerelease) ranks above its prereleases, prereleases compared with `localeCompare(..., 'en', {numeric:true})`; `isRelease` = valid and no prerelease; `releasesOnly`; `highestVersion` = first of sorted or null (returns the original name incl. `v` prefix).

`openReadinessTicket(payload,who,{product,check,now},forge)`:
1. `mayDecide(who.person, who.workspace)` else `NotAllowedToChangeReadiness` (`Person {id} may not open a ticket here: ask a Bauherr of it.`).
2. tx; `pg_advisory_xact_lock(hashtext('readiness'), product)`.
3. re-evaluate finding for `check` (fresh `loadFacts` via the pool, not the tx); must be `status==='gap' && fix.kind==='ticket'` else `ReadinessInvalid('This gap is gone or cannot become a ticket: reload the page.')`.
4. `openedTickets(product)`; if an open one for this check -> `ReadinessInvalid('Ticket #{n} is open for this gap: wait for it.')`. `previous` = number of any earlier (closed) ticket for the check.
5. `forge.openIssue({workspace,product},{title, body:'{finding.title}. {finding.detail}\n\n## The ask\n\n{ask}', reference: 'bauherr-readiness-{product}-{check}' + ('-after-{previous}' if previous)})`. `ProductObserving` -> `ReadinessInvalid('{msg} Switch the Product on in its settings, then try again.')`; other `WriteError` -> `ReadinessInvalid(msg)`; others rethrown. `reference` is the forge-write idempotency key (a re-press after closure uses `-after-N` so a new issue is created).
6. UPSERT `instance_state['readiness-tickets:<product>'].value = value || {check: issueNumber}` (jsonb merge, one key per check id).
Note the forge write happens inside the DB tx holding the lock (network call under lock; by design to stop double press). Issue later enters the factory via intake with `source.readiness = check` (see intake/candidates.ts: bot-authored issue skips Intake; its Brief goes to owner).

`openedTickets(product)`: rows from `instance_state['readiness-tickets:<product>']` (`jsonb_each_text`: key=check id, value=issue number) LEFT JOIN `records` on `product_id` + `source_number` + `data->'source'->>'readiness' = key`; `last_end` = latest event type among `TERMINAL_LIST` (`result.accepted, production.approved, ticket.closed, ticket.done-elsewhere, intake.closed, brief.discarded`) or `ticket.restored`; `item_state` = mirror issue state. `open` = no record ? (`item_state` null or `'open'`) : (`last_end` null or `'ticket.restored'`). `OpenTicket {number, recordId}`. `view.readiness` attaches ticket only for findings with `fix.kind==='ticket'`.

`fix.ts`: `checkIdOf(v)` must be in `CHECK_IDS` else `ReadinessInvalid('Unknown readiness check: reload the page.')`. `proposedChange` re-evaluates; requires gap + `fix.kind==='setting'` else `ReadinessInvalid('This gap is gone or has no proposal any more: reload the page.')`. `settingData(change, product{pathSets,riskAreas})`: required-checks -> `{requiredChecks: names.join(', ')}`; risk-areas -> `{pathSets: {...proposed, ...product.pathSets}` (existing sets WIN over same-name suggestions)`, riskAreas: unique(product.riskAreas + suggested names)}`. `describeChange`: names joined `, ` or `name: p1, p2` lines.

`suggestRiskAreas(paths)`: dirs = for each file path, first segment and first two segments (both only if there is a directory part; files at root add nothing); drop dirs containing whitespace; sorted. A dir qualifies when its LAST segment matches `/^(auth(?!or)|security|permission|payment|billing|migration|infra|deploy)/i` and its slug (`lastSegment.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-+|-+$/g,'')`) starts with a letter. Same slug merges into one set with globs `{dir}/**`. Sort by name (`localeCompare`), max 8 (`MAX_SUGGESTIONS`). `saveSuggestions(source, sets|null)`: null deletes the key, else upsert `risk-suggestions:<source>`.

`last-check`: `instance_state['readiness-check:<source>'] = {at: ISO string, error: string|null}`; load returns null if shape invalid.

### 3.5 Not started + held up

`NOT_STARTED_AFTER_MS = 3_600_000` (1 h). `waitingRows`: records `stage='verify'`, `waiting_on <> 'nobody'`, `parked IS NULL`, product has non-blank `required_checks`; latest event of type `build.submitted` or `pull.adopted` (`data.patchId`, `data.headSha`, `data.pr`) created at/before `now-1h`; join open PR `mirror_items` (same workspace, repo = `records.source_repo`, number = pe.pr, `state='open'`, `head_sha = pe.head_sha`); NO `mirror_checks` row for that item+sha; NO `checks.finished` event with same `patchId` for the record. Optional product / recordId filter. Order `pe.created_at, r.id`. `conflicts = conflict_sha IS NOT NULL AND conflict_sha = head_sha`. `waitedMinutes = floor((now - since)/60000)`.
Cause: `conflict` > `ci-down` (recent 10 PRs of that product all have zero checks and at least one PR) > `no-workflow`. Texts: conflict `The pull request conflicts with {base_ref ?? 'its base'}: a conflicting pull request gets no CI.`; ci-down `No workflow ran on the last 10 pull requests either: CI is down or missing.`; no-workflow `No workflow matched this change.` (recentPulls cached per product within a call).

`held-up`: `HELD_UP_DAYS = 30`. For `doneTickets(workspace,product,days 30,now)` time splits (views/time-load, time-split: other area): checks seconds = sum of `stay.split.ci` over stays with `stage==='verify'` and `split.ci*1000 > 3_600_000`; queued seconds = sum `split.queued` over stays; per ticket both = checks+queued. Result `{tickets: count(both>0), seconds: sum(both), checks:{tickets: count(>0), seconds}, queued:{...}}`.

## 4. Persisted data

| Table | Columns used here | Notes |
|---|---|---|
| records | id, workspace_id, product_id, source_forge, source_repo, source_number (unique with workspace_id,source_forge,source_repo), stage, waiting_on (`owner|agents|reporter|author|nobody`), rank (number), version (int, optimistic), card (jsonb `{card:'brief'|'result'|'question', reason, options:string[], text?, suggestion?, seq:int>=0}`), parked (text\|null), pr (int, set from events), data (jsonb = TicketRecord), updated_at, created_at | `data.source.{repo,number,readiness}` also queried via JSON path in SQL (proposal.ts, tickets.ts). Port: either keep JSON path queries or denormalise `readiness` + `source_*` columns |
| events | id (serial, ordering key), workspace_id, record_id, type, actor (`ACTORS` enum, events.ts), actor_id, data jsonb, created_at, updated_at | append-only; `data->>'patchId'`, `headSha`, `pr` queried by not-started |
| ticket_relations | id, workspace_id (FK cascade), from_item_id, to_item_id (FK mirror_items cascade), type varchar, created_at, updated_at; UNIQUE (from_item_id,to_item_id,type); indexes on workspace, from, to | migration `20261124_170000_ticket_relations.ts` |
| mirror_items | id, workspace_id, product_id, repo, number, kind (`issue|pr`), state (`open|...`), gone_at, head_sha, base_ref, conflict_sha, forge_created_at, title | other area (mirror) |
| mirror_checks | item_id, sha, name | other area |
| products | id, workspace_id, required_checks (text, comma list), risk_areas (text[]), path_sets (json, written by settingData), executor (`session|runner`), release_mode (`factory|direct`) | read in load.ts; written by products action |
| ticket_sources | id, workspace_id, product_id, repo, connection, branch_protected, has_agents_file, agents_file, issue_form_count, facts_at, release_facts jsonb (`ReleaseFacts`), updated_at | `release_facts` is written here; the rest by mirror/facts |
| agent_sessions | workspace_id, role, last_seen_at | `rolesSeen` |
| instance_state | key text unique, value jsonb, updated_at | keys: `readiness-check:<sourceId>` `{at,error}`; `risk-suggestions:<sourceId>` `[{name,paths[]}]`; `readiness-tickets:<productId>` `{<checkId>: issueNumber}`. Port: replace key-value hack with real tables/columns (`ticket_sources.last_check_at/last_check_error/risk_suggestions`, `readiness_tickets(product_id,check_id,issue_number)`), then migrate with import |

`ReleaseFacts` JSON: `{stagingWorkflow:str|null, productionWorkflow:str|null, versionInput:str|null, stagingAddress:str|null, commitEndpoint:bool|null, lastVersion:str|null, canWrite:bool}`.

## 5. Config

No env vars read in scope. Constants: `RECENT_PULLS=10`, `NOT_STARTED_AFTER_MS=3_600_000`, `HELD_UP_DAYS=30`, `MAX_SUGGESTIONS=8`, rolesSeen window 24 h, task cron `0 0 8 * * *` (jobs/index.ts:133, via `lib/schedule scheduled()`), task `retries:0`, task concurrency key `check-readiness`. Per-product DB settings: `required_checks`, `risk_areas`, `path_sets`, `executor`, `release_mode`.

## 6. Coupling to replace / other areas

- Payload: `payload.db.drizzle.execute(sql...)` everywhere (-> sqlx); `Payload` type as DB handle; `TaskConfig` (job.ts) -> tokio scheduled job + advisory lock (`concurrency` key); `@payloadcms/db-postgres` `sql` tag; Payload `instance_state`/`ticket_relations` collections + `payload_locked_documents_rels` column (drop in new schema). `payload.db.drizzle.transaction` -> sqlx tx.
- zod -> serde + hand validation (trim, lengths, regex ids, cross-field refinements). Keep error path strings (`criteria.0.text` style) since messages carry `path: message`.
- Node: `JSON.stringify` equality for criteria comparison (field order dependent!) -> compare structs. `localeCompare(..., 'en', {numeric:true})` -> own numeric-aware compare. `yaml.parseAllDocuments` -> `serde_yaml` multi-doc (note `serde_yaml` is archived: consider `serde_yml`/`yaml-rust2`; YAML 1.1 `on:` key parsing: the `yaml` pkg parses `on` as the string key "on" (YAML 1.2). The Rust parser must NOT coerce `on` to bool true).
- `@bauherr/adapters`: `GithubError{status}`, `TicketSource`, `Ticket{parent, blockedBy}` -> Rust adapters crate; `ReadForge`, `ForgeWriter`, `forge/errors` (`WriteError, ProductObserving, TargetNotFound, WrongItemKind`), `forge/limits.holdOf`.
- Who calls whom: record/store <- everything. decide.ts -> `dropCriteria`, `createKept`, `unfinishedParts`. engine.ts -> `setProjection/setCard/setParked`, `blockersOf`, `blockedByRecord`, `waitingEpicsOf`, `createKept`, `partsOf`. brief module -> `refusedRelations`, `stateTableProblems`. forge/relation-writes.ts -> `checkNewRelation/addRelation/removeRelation/syncForgeLink`. mirror/sync -> `syncRelations`. mirror/facts -> `saveSuggestions`, `suggestRiskAreas`. releases/* -> readiness facts/checks/release-facts. views/* -> `loadNotStarted`, `openedTickets`, `partsOf`. readiness -> mirror (`refreshFacts`, `liveSources`), releases (`refreshReleaseState`), views (`doneTickets`, `TERMINAL_LIST`), decide (`mayDecide`), memory (`Who`).
- Cycle: readiness/not-started imports `RECENT_PULLS` from readiness/checks, checks imports release-checks which imports checks types (type-only). Rust modules: avoid by putting constants in one module.

## 7. Reduce candidates

| Item | Evidence | Conf |
|---|---|---|
| `'feature'` -> `'change'` preprocess in `typeSchema` | legacy-compat of old stored records; fresh import can normalise once in the import script | high |
| `emptyRecord` default fields mirrored by zod `.default([])` | duplicate defaults; in Rust `Default` derive | high |
| `record/findings.ts` `mergeFindings` trivial | 2 callers (review, verify modules) | low (keep, trivial) |
| `record/diff.ts` | only the UI (ChatTabBody.tsx) + tests; move to the SPA (TS) and drop from the Rust core | high |
| `relations/forge-ops.ts` | single caller (forge-link.ts); inline into `sync_forge_link` | high |
| `relations/store.ts` `edgesOfItem`, `loadEdges`, `openBlockers`, `isBlocked` | `openBlockers`/`isBlocked` only referenced by tests/relations-store.test.ts (board-relations.ts `isBlocked` is a different local fn); `blockersOf` in blockers.ts supersedes them (same SQL, plus record state). `edgesOfItem`/`loadEdges` only internal | high (openBlockers/isBlocked), low (others) |
| `RelationType` generality (`types` param on every fn, `inverse`, `directed`, `loopsAllowed`, `blocksWork` flags, test "a relation type added to the list") | speculative extensibility: only 3 types exist, `relates-to` has no forge mapping and no UI found in scope (grep `relates-to` outside tests/types: verify) ; the `types` param is only varied by tests | medium: port as a closed enum with 3 variants, keep rules as match arms |
| `relates-to` type | no caller creates it in scope (relation-actions.ts UI may); confirm UI use before porting | low |
| `readiness/load.ts` `FactsFilter.now` threading, `Loaded.checkedAt/repo` | used by view only | low |
| `releaseBlockedOf` | referenced only by tests/readiness-release.test.ts (production code uses `releaseStateOf`+`evaluate` in releases/ready.ts) | high |
| `loadHeldUp`/`heldUp` splitting `Held` types | only view uses; fine | low |
| `findingOf` re-running whole `loadFacts` for a single check (3 callers: ticket, fix) | N+1-ish repeated queries; port can compute once per request | medium |
| `instance_state` key-value storage for 3 structured things | key name conventions (`readiness-check:`, `risk-suggestions:`, `readiness-tickets:`); replace by columns/tables | high |
| `ReadinessError.name = new.target.name` pattern, 3 error classes | replace by one Rust error enum | high |
| `PatchBy.runId` | never read in guard.ts (only `stage`) | medium (check other callers for logging) |
| `RECORD_FIELDS`, `RecordField` | used for `writes` typing and schema.test; in Rust the patch can be a typed struct of `Option<field>`, making `checkWrites`/`FieldNotWritable` unnecessary if the API takes a typed patch (but see gotchas: tools send arbitrary JSON patches) | medium |
| `readiness/job.ts` result `failed` count | log only | low |
| `forgeNumbers` positive-int filter + `Number()` on string ids | adapter returns strings; typed in Rust | low |
| UI-text-in-core (release check ticket texts, `UNREAD_TITLES`) | presentation in core; could stay as data table | low |

## 8. Tests covering this area (port must keep these behaviours)

Unit (pure) - `tests/core/`:
- `readiness-checks.test.ts`: each check ready/gap/unknown/note per 3.4 (required-checks suggestions and "ran on none"; ci-runs; risk-area suggestions fix and link fallback; agents-file incl. test-command detection by code span / fenced line; issue-forms; sessions only for session executor and names missing roles; branch-protection note; checks-not-started wording; list order, no duplicates); `settingData` (comma list; merge keeps existing same-name set; choose names as areas); `suggestRiskAreas` (top + second level dirs, merge same name, empty tree).
- `readiness-held-up.test.ts`: wait on checks > 1 h and queued time counted; empty input.
- `readiness-release.test.ts`: 7 checks ready on full repo and for this repo's own workflows; `it.each` missing piece -> only that check gap and release blocked; highest semver among tags+releases even without release; pre-release ranks below final, non-versions ignored; workflow parsing cases; version input exact names (`force_refresh` is gap); rendering reads no forge; all unknown + blocked before first read; direct mode -> no release gaps, no Release offered.
- `readiness-flow.test.ts` (DB): hold strip after 1 h without check, cleared by check run; no hold without required checks; cause conflict / ci-down / no-workflow; live line on readiness view; open ticket for gap (one issue, number stored, gap shows "Ticket #n open"); second press refused, no second issue; refuses non-gap, unknown person, observing product; bot-opened issue enters without Intake and Brief goes to owner; button again after closure, 2nd issue with `-after-N` reference; daily check stores facts+suggestions+time; keeps old facts and error text on forge failure.
- `releases-check.test.ts`, `releases-page.test.ts`, `forge-hold-tasks.test.ts` (skip held source in daily run), `release-harness.ts`: last check time/error persisted and cleared on next success.
- `schema.test.ts`: empty/briefed record parse, top-level field list, feature->change, version literal, each limit table (it.each), decision option bounds 2..4, trimming and blank refusal (except goal/handoff), source+criterion shape, result cost, unique ids, decision answer rules, `briefReady` (3..7 criteria incl. refusing 2 and 8, blank goal, null risk).
- `store.test.ts` (DB): create idempotent per source and under concurrency (one row); corrupt JSON names record+path; not found; patch writes+bumps version keeps other fields; refuses field outside writes / invalid / stale version; two concurrent patches -> one success one VersionConflict; many concurrent patches serialise; criteria rules (brief-only structural edits, verify-only status, verdict carry-over, new criteria open without proof, brief can't set status, proof for met/partial, waived/missing without proof, other fields free); projection+rank written without version bump and enum refusal; events order/actor/workspace, bad data/actor/record refused, corrupt stored event fails read.
- `drop-criteria.test.ts`, `fewer-rounds.test.ts` (state table rules, follow-up findings), `record-diff.test.ts` (diffLines/driftOf; UI-side).
- `relations-store.test.ts`: loop refused with named message (c3), second parent refused (c4), added type follows loop/single-parent/direction/blocks-work rules (c6), unknown type refused, blocked derived from open blockers.
- `relations-forge.test.ts`: both directions for blocked-by and sub-issue; idempotent re-add; removal both ways (c1,c2,c5); factory-only relation survives sync.
- `relations-forge-link.test.ts`: 5xx but link present = done; retry once then success; message after second 5xx; other errors unchanged.
- `relations-series.test.ts` (series filing creates relations in store+forge; repeat idempotent), `brief-relations-flow.test.ts` (kept relations created on approval; owner can remove one; created without card when approved by rule; submit refusals: two parents, loop, missing ticket; cannot drop by index not listed), `blocked-flow.test.ts` (Intake+Brief run but not Build while blocker open; no owner question; Build auto-starts when blocker PR merged; it.each blocker states), `epic-parts.test.ts` (no Result card while a part open and says which; card when last part Done; closed part counts as finished; stale Result card refused after a part was added; progress on ticket page), `relations-view.test.ts`/`ticket-relations-view.test.ts` (views area).
- e2e (`apps/server/e2e/`): `readiness.spec.ts` (counts gaps; "Require these" saves checks after confirm; "Make it a ticket" opens issue, shows `Ticket #n open` (@fake-forge); hold strip names ticket and Why gives cause; Releases section names missing version endpoint), `ticket-relations.spec.ts`, `board-relations.spec.ts`, `releases-check.spec.ts`, `product-settings.spec.ts`, `ticket.spec.ts`.

## 9. Gotchas and open questions

1. **JSON field order**: `sameStructure`/`checkPatch` compare criteria via `JSON.stringify`; port must compare values, and persist `data` canonical so equal records compare equal.
2. **Shallow merge**: `patch` replaces whole top-level fields (e.g. all of `decisions`); there is no per-item merge. The version check is the only conflict guard; callers hold `inLockedRecord` (row lock) around read-modify-write where needed. Keep both.
3. `version` is NOT bumped by `setProjection/setCard/setParked/setRank/appendEvent`; `updated_at` is. Readers cache by version (views/refine?) - confirm before changing.
4. `appendEvent` side effect: `records.pr` is only set via these two event types. If events are re-imported, `pr` must be backfilled (last event wins).
5. `createKept` swallows non-refusal errors (e.g. forge 500) without event; `recordRefusal` returns silently when error class is not in `REFUSALS`. Decide whether to surface/retry (test "files the same series again" relies on idempotent re-run).
6. `refusedRelations` loads all workspace edges of every type per Brief submit (cost), and silently passes relations whose target is not mirrored; `createKept` later raises `TargetNotFound` and only logs an event. Intended? Open question.
7. `syncRelations` makes the forge authoritative for `blocks` and `part-of`: a store-only edge disappears at next sync. `syncForgeLink` therefore writes forge first.
8. `blockersOf` treats a blocker with a record but in stage `done` OR merged as no blocker; a blocker WITHOUT record is blocker only when still open and not gone. Closed-without-merge returns state `'closed'`/`'discarded'` (still blockers in `Blocker[]`; lifecycle rule decides). Check lifecycle spec.
9. `openedTickets` depends on `records.data->'source'->>'readiness'` equal to the check id: an adopted/entered readiness issue must have `source.readiness` set by intake (intake/candidates.ts). Keep that link when redesigning the record.
10. `openReadinessTicket` evaluates facts with the pool outside the tx and does a network call inside the tx under an advisory lock; port with sqlx: keep lock key `hashtext('readiness'), product` semantics (`pg_advisory_xact_lock(int4,int4)`); `reference` makes the forge write idempotent.
11. `load.ts` picks `ORDER BY s.id LIMIT 1` source per product: multi-source products ignore later sources. Open question: is multi-repo per product a requirement?
12. `readiness()` calls `loadFacts` once and `loadHeldUp` (heavy time split over 30 days of done tickets) per render of the settings page; `findingOf` re-runs `loadFacts` per action. Rust: cache or compute lazily.
13. Cron is 6-field (seconds first). `now` is injected everywhere (`deps.now()`, `f.now`) for tests - keep a `Clock` trait.
14. Strings: `.trim()` in zod mutates stored values; `text(n)` means trimmed length 1..n, counted in UTF-16 code units in JS vs chars/bytes in Rust. Use char count (`chars().count()`) and accept the tiny divergence for emoji (surrogate pairs count 2 in JS) - import must not reject existing rows: raise limits by a margin or validate only on write.
15. `Stage`, `Actor`, `AppEvent`, `parseEvent`, `fold`, `Blocker`, `Problem`, `Who`, `mayDecide`, `OWN_ANSWER` are defined in other areas (events.ts, lifecycle.ts, fold.ts, module.ts, memory, decide.ts, decisions.ts); this spec assumes their contracts.
16. YAML: GitHub `on:` key and GitLab parsing differences; `jobRunsOnDefault` is a heuristic (`rule.if.includes(branch)`); glob patterns in `branches` (e.g. `main`, `release/*`) match only by literal equality, `*` or `**`. Keep exactly or improve consciously (tests pin current behaviour).
17. Open: keep the Payload-era `payload_locked_documents_rels` and generic columns? No (drop). Open: convert `instance_state` keys into columns during import (needs import mapping for the three key families).
18. Open: `relates-to` and `inverse`/`directed` generality (section 7): confirm UI/MCP usage before dropping.
