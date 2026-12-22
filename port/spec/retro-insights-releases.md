# Spec: retro / insights / releases

Source root: `apps/server/src/core/`. All paths below relative to it unless noted. Line counts from `wc -l`.

## 1. Purpose and inventory

- **retro**: owner-led retrospective. Builds a figures "opening" for a time range, runs an LLM conversation that proposes Memory-document edits and new tickets, lets a Bauherr keep/discard/edit each, then applies (writes Memory docs, opens forge issues).
- **insights**: pure/SQL figures per range (accepted tickets, send-backs, cost, ...), outlier detection, range resolution (dates / tag / last release). Feeds retro.
- **releases**: reads forge release state, proposes next version, generates user-facing release notes (LLM + deterministic fallback), runs a 6-step idempotent release pipeline (tag, deploy, wait, check, publish, tell) driven by a 1-minute job.

| Path | Lines | Role |
|---|---|---|
| retro/apply.ts | 101 | apply outcome: save docs, open tickets, state -> applied |
| retro/changes.ts | 33 | pure: apply a DocumentChange to markdown; undecidedCount |
| retro/converse.ts | 167 | start/prepare/send/accept; LLM ask+retry; range resolve |
| retro/history.ts | 80 | SQL: ticket titles, run count, ticket notes; forge instruction files |
| retro/model.ts | 11 | `RetroModel` type, `ChatTurn`, `ModelUnavailable`/`ModelNotConnected` |
| retro/opening.ts | 96 | build `Opening` (figures+history+far-off tickets), `rangePreview` |
| retro/outcome-edit.ts | 46 | decideChange / editChange / decideTicket |
| retro/outcome.ts | 75 | buildOutcome from agreed proposals; `targetOf` |
| retro/prompt.ts | 47 | LLM turns, `parseReply`, RETRY_LINE |
| retro/schema.ts | 118 | zod schemas (Proposal, Reply, Outcome, Opening, Parts), error classes |
| retro/store.ts | 166 | SQL for `retros`, `retro_messages` |
| insights/figures.ts | 165 | load per-ticket facts, figures, previous-range compare |
| insights/outliers.ts | 42 | far-off figures/tickets |
| insights/range.ts | 69 | Range, semver compare, resolveRange, previousRange |
| insights/report.ts | 32 | rangeReport = figures + far-off with 3 earlier ranges |
| releases/forge-text.ts | 32 | notes -> markdown for forge release body |
| releases/job.ts | 12 | Payload task `advance-releases` |
| releases/live.ts | 24 | which published version a record shipped in |
| releases/merged.ts | 61 | merged PR tickets of a source (SQL) |
| releases/notes-areas.ts | 21 | AREAS table, area classifier |
| releases/notes-store.ts | 193 | ticket facts, read/write/edit/add/remove release_notes |
| releases/notes-text.ts | 33 | text sanitising helpers |
| releases/notes.ts | 218 | classify, LLM prompt/parse, plain fallback, mergeNotes |
| releases/panel.ts | 58 | ReleasePanel/RunView DTOs |
| releases/ready.ts | 87 | readyToRelease: tags, tickets, proposal, refusal |
| releases/run-steps.ts | 62 | step ids, schemas, labels, question |
| releases/run-store.ts | 172 | SQL for `product_releases`, lease claim |
| releases/run.ts | 263 | pipeline: start/advance/answer; `createReleaser` |
| releases/state.ts | 76 | read forge release state, store into `ticket_sources.release_state` |
| releases/version.ts | 44 | bump + next version + validVersion |
| releases/view.ts | 104 | releasesPage view, `partition`, `sourceOf` |

Total 2708 lines. Tests ~2550 lines (section 8).

## 2. Public surface

Convention: `payload` = DB handle (port: pool). `Who = {person:{id,role,workspaceIds}, workspace}`. `mayDecide(person, ws)` = Bauherr role AND ws in person.workspaceIds (decide.ts:53).

### 2.1 retro

| Fn | Behaviour | DB | External |
|---|---|---|---|
| `startRetro(p,deps,who,{product,range,label}) -> id` | guard; return existing "unopened" retro (same ws/product/label, state open, zero messages) else resolve range, compute opening, insert retro | retros R/W, + opening queries | forge (tags) if range by tag/lastRelease |
| `prepareOpening(p,deps,who,id)` | guard, load; if messages exist return; else ask LLM with no messages, insert first message exactly once (txn + `FOR UPDATE` + NOT EXISTS) | retros, retro_messages | LLM, forge getFile |
| `sendMessage(p,deps,who,id,text)` | trim; empty -> RetroInvalid "Write an answer first."; insert owner msg; ask LLM with all msgs; insert assistant msg (`parts={proposals, raw=JSON.stringify(reply)}`); union `reply.agreed` filtered to known proposal ids into `retros.agreed` | retro_messages W, retros.agreed W | LLM |
| `acceptProposal(p,who,id,proposalId)` | unknown id -> RetroInvalid "This proposal does not exist."; add to agreed | retros.agreed | - |
| `proposalsOf(messages) -> Map<id,Proposal>` | later message overrides earlier proposal with same id | - | - |
| `rangeOf(p,who,input,now) -> Range` | if input has `tag` or `lastRelease`: load product row, forge reader; else no forge (forge stub throws RetroInvalid "This range needs a release."); `resolveRange` | products/ticket_sources/connections | forge listTags, releaseByTag |
| `buildOutcome(p,who,id) -> Outcome` | guard; state applied -> RetroInvalid; agreed ids -> proposals; per scope (factory, workspace, product) doc `{scope, base=current doc text, changes}`; tickets from agreed proposals with `ticket`; preserves earlier decisions/edits/numbers (spread of previous change over fresh); saves `outcome`, state `outcome` | retros W, memory docs R | - |
| `decideChange/editChange/decideTicket` | guard; require outcome else RetroNotFound "This Retro has no outcome yet."; applied -> RetroInvalid "This Retro is already applied."; edit empty -> RetroInvalid "A change cannot be empty: discard it instead."; add trimmed; saves with current state | retros.outcome | - |
| `applyRetro(p,{writer,factoryRepo},who,id) -> Outcome` | see 3.1 | retros, memory docs W, ticket_sources R | forge writer.openIssue |
| `applyChange(body,change)`, `applyKept(base,changes)`, `undecidedCount(outcome)` | pure markdown edit (3.1). ALSO imported by client UI (OutcomeChange.tsx, RetroOutcome.tsx) | - | - |
| `parseReply(raw)`, `turnsOf`, `openingTurn`, `OPEN_LINE`, `RETRY_LINE` | prompt shaping | - | - |
| `ticketTitles`, `runCount`, `ticketNotes`, `instructionFiles`, `INSTRUCTION_FILES=['AGENTS.md','CLAUDE.md']` | history facts for prompt/UI | records, mirror_items, stage_runs, events | forge getFile (errors swallowed) |
| `buildOpening`, `rangePreview`, `SHOWN_FIGURES`, `HISTORY_POINTS=4` | opening DTO / preview counts | via insights | - |
| `loadRetro(p,ws,id)`, `retrosOfProduct(p,ws,product)` (id DESC), `messagesOf`, `createRetro` etc. | store | retros, retro_messages | - |
| `RetroModel=(workspace,system,turns)=>Promise<string>`, `ChatTurn`, `ModelUnavailable`, `ModelNotConnected` | LLM seam; ALSO used by refine/turn.ts, requests/turn.ts, steer/turn.ts | - | - |

Error classes: `RetroError` base; `RetroNotFound`, `RetroInvalid`, `RetroUndecided` (messages quoted in-code; UI shows `.message`). Also `NotAllowedToChangeMemory` (memory.ts).

### 2.2 insights

| Fn | Behaviour |
|---|---|
| `loadTickets(p,{workspace,product?,range}) -> TicketFacts[]` | tickets accepted in range (3.2), sorted by recordId |
| `figuresOf(tickets) -> Figures` | 12 keys, see 3.2 |
| `rangeFigures(p,filter)` | `{range,tickets,figures:{key:{value,previous}}}`; `previous` null when previous range has zero tickets |
| `rangeReport(p,filter) -> RangeFigures & {farOff:{figures:FigureKey[],tickets:FarOffTicket[]}}` | uses 3 earlier ranges (`HISTORY_RANGES=3`), only non-empty ones |
| `farOffFigures`, `farOffTickets`, `isFigureFarOff` | consts `FIGURE_FACTOR=2`, `TICKET_MARGIN=1`, `TICKET_PERCENTILE=0.9`, `MIN_OTHER_TICKETS=3` |
| `resolveRange(input,{now,repo,forge}) -> Range`, `previousRange`, `compareVersions`, `highestVersionTag` | `compareVersions` used by UI retro-start.ts |
| `acceptedAt(events)`, `cameBackOf(verifyRounds)=max(0,n-1)` | pure |

### 2.3 releases

| Fn | Behaviour | DB | Forge |
|---|---|---|---|
| `createReleaser(payload, deps?)` -> `{ready, start, advance, advanceRunning, answer}` | facade; `deps=defaultDeps(payload)` (`WriterDeps`: `now()`, `backend(connectionId)`) | - | - |
| `startRelease` / `start(input,ask)` | see 3.3; returns run after first `advanceRelease` | product_releases, release_notes | via advance |
| `advanceRelease(ctx,id)` | claim; run pending steps; unclaim | product_releases | per step |
| `advanceRunning(ctx) -> n` | for each running id (ASC): skip if `holdOfProduct`; else advance; count | product_releases | - |
| `answerRelease(ctx,at,id,option)` | options `check-again`, `release-fixed-later` | product_releases | - |
| `readyToRelease(p,{workspace,product},now) -> ReleaseReady|null` | null when source has no `release_state` | ticket_sources, product_releases, records | none (stored state) |
| `releasePanel(p,at,now) -> ReleasePanel|null` | DTO for UI | - | - |
| `releasesPage(p,{workspace,product?}) -> ReleasesView` | page data; reads stored state only | products, ticket_sources, ... | none |
| `partition(state,merged,unfinished)`, `sourceOf` | exported from view.ts, used by ready.ts | - | - |
| `mergedTickets(p,sourceId) -> MergedTicket[]` | merged PRs linked to records | mirror_items, records, events | - |
| `writeNotesFor(p,Where,tickets,ask)`, `readNotes`, `editItem`, `addItem`, `removeItem`, `ticketFacts`, `UNRELEASED='unreleased'` | notes CRUD | release_notes, records, mirror_items | LLM via `AskModel` |
| `classify`, `generate`, `plainNotes`, `limitNotes`, `notesPrompt`, `mergeNotes`, consts `MAX_NEW=5 MAX_FIXED=3 MAX_SENTENCE_WORDS=20 TITLE_WORDS={min:2,max:4}` | notes engine | - | - |
| `forgeText(items,internal,link)`, `nothingVisible(internal)` | markdown; UI imports both | - | - |
| `AREAS`, `AREA_NAMES`, `isArea`, `emojiOf`, `areaOf` | UI imports `AREA_NAMES`, `AreaName` | - | - |
| `liveVersionOf(p,{workspace,recordId}) -> {version,notes,at}|null` | called by views/request-story.ts | product_releases | - |
| `refreshReleaseState(p,source,forge)` / `readReleaseState(repo,forge)` | called by readiness/refresh.ts after each facts refresh | ticket_sources.release_state W | listReleases, listTags, tagSha, getCommitDate, latestDeployment(production|staging), listChecks |
| `releaseStateSchema`, `checksOf`, `ReleaseState` | stored-state shape | - | - |
| `bumpOf`, `nextVersion`, `validVersion` | version.ts | - | - |
| `advanceReleasesTask(schedule)` | Payload task `advance-releases` | - | - |

Call sites outside scope: `src/app/(app)/(shell)/releases/actions.ts` (server actions: write/edit/add/remove notes, release, answer), `.../releases/page.tsx`, `.../memory/retro/actions.ts`, `.../memory/retro/[id]/page.tsx`, `.../outcome/page.tsx`, `lib/retro-wiring.ts`, `lib/retro-start.ts`, `lib/retro-range.ts`, `lib/retro-model.ts`, `jobs/index.ts:134` (`advanceReleasesTask(scheduled('0 * * * * *'))`), `core/readiness/refresh.ts:20`, `core/views/request-story.ts`.

## 3. State machines and invariants

### 3.1 Retro

State (`retros.state`): `open` -> `outcome` -> `applied`. No other transitions.

| Event | From | To | Guard / effect |
|---|---|---|---|
| createRetro | - | open | `agreed=[]`, opening set, no outcome |
| first assistant message | open | open | exactly once per retro (row lock + NOT EXISTS) |
| sendMessage / acceptProposal | open/outcome | same | adds to `agreed` (set union, order kept); never removes |
| buildOutcome | open/outcome | outcome | refuses if applied; recomputed from CURRENT agreed + latest proposals + current doc bases; per-id previous change fields (incl. decision, edited `add`) override fresh; `saved` and ticket `number`/`decision` preserved |
| decide/edit | outcome | outcome | refuses if applied; `saveOutcome(...,retro.state)` (keeps state) |
| applyRetro | outcome | applied | below |

Notes: `sendMessage`/`acceptProposal`/`prepareOpening` do NOT check state (usable after outcome/applied). `startRetro` guard: only Bauherr of ws.

`applyRetro` order (resumable, every step persisted):
1. load retro; no outcome -> RetroNotFound; state `applied` -> return outcome (idempotent, before any permission check).
2. `checkPerson`: not mayDecide -> RetroInvalid "Only a Bauherr of this Workspace holds a Retro."; any KEPT change in scope `factory` and role != `admin` -> NotAllowedToChangeMemory "Only an Admin applies a change to the Factory document."
3. `undecidedCount>0` (changes + tickets with decision `undecided`) -> RetroUndecided "Keep or discard every change first."
4. For each document having >=1 kept change, skipping scopes in `outcome.saved`: read current doc, `applyKept(body, changes)`, `saveDocument(payload,who,target,body,'retro')` (reason `retro`), append scope to `saved`, `saveOutcome(...,'outcome')` after EACH scope.
5. For each ticket with decision `keep` and `number===null`: target = factory ? product bound to the `ticket_sources` row whose `lower(repo)=lower(factoryRepo)` (lowest id; missing -> RetroInvalid "Connect {repo} as a Product first: factory tickets open there.") : the retro's product. `writer.openIssue(target,{title, body:`${body}\n\nFrom the Retro of ${YYYY-MM-DD of retro.created_at}.`, reference:`bauherr-retro-${retroId}-${ticket.id}`})`; store `number` in ticket; `saveOutcome(...,'outcome')` after EACH ticket.
6. `saveOutcome(done,'applied')`.
Idempotency: `saved[]`, ticket `number`, forge `reference` key. Crash between steps resumes safely. Not transactional.

`applyChange(body, change)` exact:
- `lines = body==='' ? [] : body.replace(/\n+$/,'').split('\n')`.
- target = index of first line with `line.trim() === change.remove.trim()` (only when `remove !== null`).
- target found: replace that line with `change.add` (single string, may contain newlines).
- else insert: find heading line where `line.trim() === '## '+section`; none -> append `''` (only if lines non-empty), `## {section}`, `add`; found -> section end = next line starting `## ` (or EOF), then back over trailing blank lines (never above heading+1); insert `add` there.
- result = `lines.join('\n') + '\n'`. Sections enum `SECTIONS=['All stages','Brief','Build','Review','Verify']` (memory-sections.ts). `DOCUMENT_SCOPES=['factory','workspace','product']` (memory.ts:6).

LLM contract (`converse.ask`): system = `deps.skill()` (file `skills/retro.md` via `lean.ts retroSkill`); turns = `[openingTurn(context), ...messages]`; opening turn text `"Open the Retro. The context as JSON follows.\n"+JSON(context)`; context = `{label, opening, notes: ticketNotes, documents:{factory,workspace,product}, files}`. Owner msgs -> role user body; assistant msgs -> role assistant `parts.raw ?? body`. `parseReply`: substring from first `{` to last `}`, JSON.parse, `replySchema`; failure -> RetroInvalid "The factory answered in a form I could not read." On RetroInvalid (only) ONE retry: turns + assistant raw + user `RETRY_LINE` ("Answer again as the one JSON object described in your instructions, and nothing else."); second failure propagates. Other errors propagate.

`replySchema`: `{message: trimmed non-empty string, proposals: Proposal[] default [], agreed: string[] default []}`. `Proposal`: `id` text, `level` in `['product','workspace','factory','ticket']`, `title`, `cause` default '', `evidence` int[] default [] (record ids), `confidence` high|medium|low default medium, `change?{section(enum),remove?(null default),add}`, `ticket?{title,body,repo:'product'|'factory'}`; refine: level `ticket` requires `ticket`, all others require `change`. In `buildOutcome`, proposals are placed into a doc only when `proposal.level === scope && proposal.change` (so level `ticket` never; `ticket` taken when `proposal.ticket` present regardless of level).

Opening: `Opening = {counts:{accepted,runs,questions}, figures:[{key,value,previous,history[],farOff}], tickets:[{recordId,title,verifyRounds,sendBacks,failedRuns,questions,off[]}]}`. `SHOWN_FIGURES` = ticketsAccepted, firstTryShare, sendBacks, verifyRoundsPerTicket, failedRuns, questions, secondsToAccepted, costUsd, correctionsCameBack. `history` = value of same key in the last <=4 earlier retros of the product (retrosOfProduct id DESC, slice 4, reversed to oldest first; null when absent) + current value. `OFF_LABEL`: verifyRounds "Many verify rounds", sendBacks "Sent back often", failedRuns "Failed runs", questions "Many questions". Title fallback `Ticket {id}`.

`ticketNotes`: events `type IN ['result.sent-back','verify.changes','question.asked','question.answered','run.failed','owner.note','brief.changes-requested']`, order by id; note = join(' | ') of string values of data keys `note,reason,text,option`, cut to 300 chars (`NOTE_LIMIT`). `instructionFiles`: each of AGENTS.md, CLAUDE.md `forge.getFile(repo,path)`, content cut to 4000 (`FILE_LIMIT`); any error -> returns what was read so far (silent).

### 3.2 Insights

Accepted ticket: record has an event `result.accepted` or `ticket.done-elsewhere` (`ACCEPTING`). `acceptedAt(events)` (events ordered by id):
- idx = LAST accepting event; none -> null.
- any `result.sent-back` AFTER idx -> null.
- last of (`ticket.closed`,`ticket.restored`): if it is `ticket.closed` -> null.
- else `events[idx].at`.
Ticket counted iff acceptedAt not null AND start defined AND `from <= doneAt < to` (half-open). Candidate set from SQL: events of accepting type with `from <= created_at < to` joined to records filtered by `r.workspace_id` (+ `r.product_id`). Start = first `intake.accepted` event, else first event.

TicketFacts: `sendBacks` = count `result.sent-back`; `verifyRounds` = count `verify.changes`; `failedRuns` = stage_runs with status `failed`; `questions` = count `question.asked`; `seconds = max(0,(doneAt-start)/1000)`; `costUsd` = sum of `stage_runs.cost_usd` where `cost_source='gateway'` (else 0); `findings{spec,standards,security}` = counts of `records.data.findings[].axis` (AXES).

Figures (12 keys, `FIGURE_KEYS` order): ticketsAccepted=n; firstTryShare=mean(sendBacks==0 ?1:0) (null if n=0); sendBacks=sum; verifyRoundsPerTicket=mean; failedRuns=sum; questions=sum; secondsToAccepted=median (null if empty; even count = mean of middle two, `views/insights.ts:26`); costUsd=sum; findingsSpec/Standards/Security=sum; correctionsCameBack=sum(max(0,verifyRounds-1)). `previous` = same figure over `previousRange` (same length directly before), null if that range has 0 tickets.

Ranges: `previousRange` = `{from: from-len, to: from}`. `resolveRange`: `{from,to}` | `{since}` (to=now) | `{tag}` | `{lastRelease:true}` (tag = highest version tag from `listTags`, regex `^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$`, no build metadata). Tag date = `releaseByTag(repo,tag).createdAt` else Error `no release date for tag X`; none -> Error `no version tag found`; `from>=to` -> Error `a range must start before it ends`. `compareVersions` semver incl. pre-release (numeric ids numeric, release > its pre-releases, longer prerelease set wins on prefix tie), throws `not a version tag: X`.

Far-off figures: `isFigureFarOff(value, earlier[])`: median of non-null earlier values = ref; far off iff value!=null, ref!=null, ref>0, `value > 2*ref`. Earlier = figuresOf of each non-empty one of 3 earlier ranges. Far-off tickets: per metric in `[verifyRounds,sendBacks,failedRuns,questions]`, per ticket: others = other tickets' metric; skip if `others.length < 3`; `limit = percentile(others,0.9)+1`, percentile = `sorted[max(0,ceil(0.9*n)-1)]`; far off iff `value > limit`. Output order: metric-major then ticket order.

### 3.3 Releases

Run state (`product_releases.state`): `running`, `failed`, `done`, `abandoned`. Steps (in order, `STEP_IDS`): `tag, deploy, wait, check, publish, tell`; step status `todo|done|failed`; step fields `{id,status,link,detail,at,started?}`. UI-derived `doing` = first non-done step when run `running` and step `todo`.

Constants: `DEPLOY_LIMIT_MINUTES=30`, `LEASE_MINUTES=2`, versions list `MAX_VERSIONS=20`, release notes cap `NOTES_MAX=20_000` chars, check `PASSED=['success','neutral','skipped']`, `OPTIONS=['check-again','release-fixed-later']`.

| Event | From | To | Notes |
|---|---|---|---|
| start (new version) | none / abandoned existing | running | see start below |
| step ok | running | running | step `done`, `at=now ISO`, link/detail stored, persisted per step |
| `wait` returns waiting | running | running | persisted, stops loop this tick |
| step throws StepFailed/any Error except ProductObserving | running | failed | step `failed`, `detail=msg`, `failure=msg` |
| all steps done | running | done | |
| answer `check-again` | failed | running | failed steps -> `todo`, detail null; then advance immediately |
| answer `release-fixed-later` | failed | abandoned | refused (no-op) if `publish` step done |
| ProductObserving | any | unchanged | rethrown; step not marked failed; claim released |

`startRelease(ctx,{workspace,product,version,notesLink},ask)`:
1. `runByVersion(product,version)` exists and state != abandoned -> return it (idempotent, no checks).
2. `readyToRelease`; null -> ReleaseRefused "The repository has not been read yet."; `refusal` -> ReleaseRefused(refusal); `!validVersion(version, ready.tags)` -> ReleaseRefused "`{v}` is already used or is not a version number such as v1.2.3."
3. `writeNotesFor(..., version=UNRELEASED, ready.merged, ask)` (side effect even if step 4 fails).
4. body = `forgeText(notes.items, notes.internal, notesLink)`.
5. Txn `inLockedProduct` (`SELECT id FROM products WHERE id=$1 FOR UPDATE`): re-check no run in (`running`,`failed`) else ReleaseRefused "Another release of this product is not finished yet."; INSERT run (`state running`, `steps=newSteps()`, `tickets=ready.tickets`, `sha=ready.sha`, `body`); copy `release_notes` row `version='unreleased'` to `version=input.version` `ON CONFLICT DO NOTHING`.
`createReleaser.start` then calls `advanceRelease`.

`readyToRelease`: source = first `ticket_sources` row (by id) of product/ws; state = `release_state`. `unfinished` = versions of runs with state != done and no done `publish` step. `partition(state,merged,unfinished)` -> ready tickets = merged tickets with `mergedAt >` last real release `at` (releases = non-prerelease, not in unfinished). `finished` = done runs whose version is not yet in `state.versions`; their tickets are removed from ready ("counts a finished release as last at once"). tags = state tags minus unfinished + finished run versions; `used` = ALL run versions of product; `bump = bumpOf(changeFacts)`; `proposal.version = nextVersion(tags,bump,used)`; `sha = state.staging.sha ?? ''`. refusal precedence: open run (`Releasing {v} is not finished yet.`) > product not found > mode direct ("This product releases without the factory.") > blocked ("The repository has release gaps. Fix them in the product settings first.") > zero tickets ("Nothing was merged since the last version.") > no staging sha ("Staging reports no deployment, so there is no build to release.").

Version rules: `bumpOf`: any `breaking` -> major; any (not bug and tags include `visible`) -> minor; else patch. `breaking` = PR title `^[a-z]+(\([^)]*\))?!:` (case-insens.) or label `breaking` (PR or issue labels, case-insens.). `nextVersion`: base = highest release (non-prerelease) of `existing`; none/unparseable -> null; major bump only if base.major>0 (else minor+1); minor -> minor+1,patch 0; patch -> patch+1; prefix `v` of base kept; while candidate (v-insensitive) is in `existing ∪ used` -> patch+1. `validVersion`: semver, no `-`, not equal (v-insens.) to any existing. SEMVER in readiness/release-facts.ts:97 allows `+build`.

Step semantics (all re-entrant):
- `tag`: `writer.draftRelease(target,{tag:version,sha,name:version,body})`; returned `release.sha != run.sha` -> StepFailed "`{v}` already exists on another commit than {sha7}."; stores `forge_release` id; link = release url. Stays a draft until `publish`.
- `deploy`: read `latestDeployment(repo,'production')`; "seen" iff its sha == run.sha and state != `failure`. If not seen and step not `started`: `loadFacts` -> `facts.release.productionWorkflow` and `versionInput` required else StepFailed "The production workflow or its version input is not known. Read the repository again."; `writer.startDeploy(target,{workflow, ref: version, inputs:{[versionInput]: version}})`; set `step.started=true`; persist (so a failure after start never restarts the deploy). Link = `{repoUrl}/-/pipelines` (gitlab) else `{repoUrl}/actions`.
- `wait`: latest production deployment; "ours" iff sha == run.sha. `failure` -> StepFailed "The production deploy failed."; `success` -> link=its url, done; else if `now - Date.parse(deployStep.at) >= 30min` (deploy step `at` = time deploy step finished) -> StepFailed "Production did not report {sha7} within 30 minutes."; else `waiting`.
- `check`: latest production deployment must have `url` (else "Production reports no address to check."); `forge.commitEndpoint(repo,{url,sha})` false -> "Production does not show commit {sha7}."; link = url.
- `publish`: `writer.publishRelease(target, forgeRelease ?? version, body)`; link = url.
- `tell`: for each ticket in run.tickets: find `mirror_items` id (ws, repo, number, kind issue) else skip; `writer.commentOnTicket({recordId,itemId},{key:`released-${version}`, body:`Released in ${version}.`})` (key makes it idempotent); then DELETE `release_notes` where version='unreleased'; detail `"{n} tickets"`.
- `placeOf`: first `ticket_sources` of product/ws joined to `connections.kind`; `deps.backend(connection_id).forge` gives read forge. Throws (zod) if no row.
Lease: `claim` = `UPDATE ... SET claimed_at=now() WHERE id AND state='running' AND (claimed_at IS NULL OR claimed_at < now()-2min) RETURNING id`; not claimed -> just return current row. `unclaim` in `finally`. Only `running` runs advance.
`runStep`s run sequentially in one tick until `waiting` or failure; each step persists immediately. `advanceRunning` swallows nothing: an exception in one run aborts the rest of the tick (job `retries:0`, `concurrency` key `advance-releases`, schedule every minute).

Question for failed run: `{text:"Releasing {v} stopped: {failure ?? 'a step failed'}", options}`; options = both unless publish done -> only `check-again`. Step labels (exact): tag "Tag {v} and a draft release created"; deploy "Production deploy started with build {sha7}"; wait "Waiting for the production deploy to finish"; check "Production reports {sha7}"; publish "Release notes published"; tell "Requesters told their change is live".

Release state read (`readReleaseState`): releases = `listReleases`; tags = union(`listTags`, release tags); keep only non-prerelease semver; sort desc; first 20; per tag `sha = release.sha ?? tagSha`; `at = release.createdAt ?? getCommitDate(sha)` (valid dates only, ISO); `notes = (release.body ?? '').slice(0,20000)`; `olderAt` = date of the 21st tag. production = latest `production` deployment `{sha, tag = version whose sha equals}`; staging = latest `staging` deployment + `checksOf(listChecks(sha))` (`none` if empty; `running` if any status != completed; `passing` if all conclusions in PASSED; else `failing`). Persisted in `ticket_sources.release_state`.

`partition` past versions: ascending by `at` (null = -inf); window per version = `(prev.at or olderAt or -inf, at]`; `changes` = merged tickets with mergedAt in window; `notes` null if blank; returned newest first.

### 3.4 Release notes engine (releases/notes*.ts)

`classify(tickets)`: visible = `visible` flag (a `result.changes[].tag=='visible'`); features = visible non-bug; a visible BUG whose `names` (related tickets from `data.relations[].ticket` + `#N` refs in title/goal/issue body, excluding self, regex `(?<![\w/.-])#(\d+)`) contains a visible feature's number is a follow-up, folded into the first such feature (`followUps`, `followUpChanges`); not listed. listed = visible non-follow-ups, `area = areaOf(...risk.areas, title)`; `internal = total - visible`.
`areaOf`: lowercase haystack, first AREA with any word as substring; default `Factory`. AREAS (name, emoji, words): Memory 🔖 [memory,retro,document,skill]; Tickets 🎫 [ticket,plan,result,card,picture,mockup,proof]; Products 📦 [product,repository,readiness,connection]; Releases 🚀 [release,version,staging,production]; Requests 💬 [request,comment,conversation,chat]; Settings ⚙️ [setting,workspace,account,sign-in,login,model]; Factory 🏭 [].
`generate`: no listed -> []; call `ask(system,user)`; `limitNotes(raw)` null -> `plainNotes`; any throw -> `plainNotes`.
LLM answer parse: strip ```json fences, `{"items":[...]}`; each entry `{kind,area?,title?,text,tickets[]}`. `claim`: tickets deduped, must be owned (listed or follow-up) and unused; first ticket decides kind from ticket type (bug->fixed, else new, "section follows ticket type, not model answer"); tickets of other kind are "cut" and become their own plain items. Item text = `sentence(text,20)`; area = model area if valid else ticket's area; `new` title = `title(heading,4)` if >=2 words else generated `titleOf`; `fixed` title null. New items include follow-ups of covered tickets. `limits`: first 5 `new`, first 3 `fixed`. Result empty while listed non-empty -> null (fallback).
`plainItem`: text = `sentence(changes[0] || goal || title, 20)` or `sentence(title,20)` or default ("Something works correctly again." fixed / "This works better now." new); `titleOf`: `title(entry.title,4)` >=2 words else pad with area, else `"{area} update"`.
`mergeNotes(existing, fresh, release)`: kept = existing items that are edited OR added OR removed AND have a ticket in release; covered = tickets of kept non-added items; open counts exclude removed; fresh items kept if no ticket in covered and within remaining room (`MAX - open`, min 0); result = kept ++ added-fresh. So: non-touched existing items are always regenerated; added items of another release are dropped.
Text sanitising (`clean`): strip HTML tags, emails, URLs, refs `(owner/repo)?#N`, chars `@ ` * _ [ ] < >`, collapse whitespace, strip leading `- * •`. `sentence`: first sentence, <=N words, trailing `,;:` stripped, capitalised, ends with `.` unless `.!?`. `title`: strip trailing `.!?:;,`, <=N words, capitalised.
Edit rules (`notes-store`): `cleanEdit`: area valid else `Factory`; `fixed` title null; `new` title via `title(...,4)` and blank if <2 words; text = `sentence(text,20)`. `editItem` applies only if text non-empty and (fixed or title non-empty), sets `edited:true`. `addItem`: ignored if text empty or (new and no title); new item `{id:uuid, edited:false, added:true, removed:false, tickets:<release ticket numbers>}`. `removeItem`: added -> deleted; else `removed:true`. All three: no-op when no stored row. `writeNotes` upsert on `(product_id,version)`; `generated_at` updated only when regenerating (`regenerated=true`).
`forgeText`: sections `## ✨ New and improved` (kind new), `## 🔧 Fixed` (kind fixed); non-removed items only; line `- **{inert(title)}** ({emoji} {area}): {inert(text)}` or (fixed) `- ({emoji} {area}): {inert(text)}`; empty -> `Nothing visible to users in this version{; N internal change(s) not listed}.`; final paragraph `[Read the full release notes in Bauherr]({link})`; sections joined by blank line. `inertBlock` (requests/markdown.ts:15) defuses mentions/closing keywords/links/HTML (test 'neutralises mentions, closing keywords, links and HTML').
`merged.ts` `visible` = record `data.result.changes` has tag `visible`; `acceptedAt` = min event time of accepting events.

## 4. Persisted data

Owned (hand-written SQL, Payload-created tables, `workspace_id` FK ON DELETE cascade, `updated_at`, `created_at`):

| Table | Columns used | Notes |
|---|---|---|
| `retros` | id serial, workspace_id int, product_id int NOT NULL, range_from/range_to timestamptz, range_label varchar, state varchar (`open|outcome|applied`), agreed jsonb (string[] proposal ids), opening jsonb (Opening), outcome jsonb (Outcome), created_by varchar (person id as string), created_at, updated_at | product_id FK to products; messages FK `retro_id` ON DELETE set null (migration 20261124_110000) |
| `retro_messages` | id, workspace_id, retro_id, role (`assistant|owner`), body, parts jsonb `{proposals,raw}` nullable | ordered by id; "raw" = whole reply JSON re-sent to LLM |
| `release_notes` | id, workspace_id, product_id, version varchar (`unreleased` or tag), items jsonb (NoteItem[]), internal_count numeric, generated_at, ... | unique `(product_id,version)` (index `product_version_idx`) |
| `product_releases` | id, workspace_id, product_id, version, sha, state (`running|failed|done|abandoned`), steps jsonb (Step[]), body varchar, tickets jsonb (`[{recordId,number}]`), forge_release varchar (draft id), failure varchar, claimed_at timestamptz (lease), ... | no unique on (product,version) in code; lookup `runByVersion` takes first |
| `ticket_sources.release_state` jsonb (column on another area's table) | `{production:{sha,tag}|null, staging:{sha,checks}|null, versions:[{tag,at,notes,url}], olderAt}` | written by `refreshReleaseState`, read everywhere |

JSON shapes:
- `Outcome = {documents:[{scope, base, changes:[{id,title,section,remove|null,add,decision}]}], tickets:[{id,title,body,repo,decision,number|null}], saved: scope[]}`; `decision` in `undecided|keep|discard`.
- `NoteItem = {id uuid, kind new|fixed, area AreaName, title|null, text, tickets:int[], edited, added, removed}`. `readNotes` silently drops items failing the schema.
- Step JSON: see 3.3. `started?` only on deploy.

Read-only from other areas:
- `records` (id, workspace_id, product_id, source_repo, source_number, pr, data jsonb: `type` ('bug'), `goal`, `risk.areas[]`, `relations[].ticket`, `result.changes[{text,tag}]`, `findings[{axis}]`).
- `events` (id, record_id, type, data jsonb, created_at). Types used: `result.accepted`, `ticket.done-elsewhere`, `result.sent-back`, `verify.changes`, `question.asked`, `question.answered`, `run.failed`, `owner.note`, `brief.changes-requested`, `intake.accepted`, `ticket.closed`, `ticket.restored`.
- `stage_runs` (record_id, status, cost_usd, cost_source). `mirror_items` (id, workspace_id, repo, number, kind issue|pr, state, source_id, gone_at, forge_closed_at, title, body, labels jsonb). `ticket_sources` (id, workspace_id, product_id, repo, connection_id, facts_at, release_state). `connections` (id, kind). `products` (id, workspace_id, name).
- Memory documents via `memory-documents.ts` `readDocument/saveDocument` (targets `{scope:'factory'}`, `{scope:'workspace',workspace}`, `{scope:'product',workspace,product}`).
- `lastCheck` (readiness/last-check.ts) for the releases page.

## 5. Config

| Name | Where | Default / use |
|---|---|---|
| `BAUHERR_FACTORY_REPO` | lib/retro-settings.ts | `getbauherr/bauherr`; repo for `ticket.repo==='factory'` |
| `GATEWAY_URL` | app/lib/retro-model.ts | missing -> ModelNotConnected "The model gateway is not set up: connect a model provider first." |
| workspace `gatewayKey` (encrypted, `lib/secrets.decrypt`) | same | missing -> ModelNotConnected "This Workspace has no gateway key yet." |
| model | `tierModels(payload,ws).standard` | LLM call: POST `{GATEWAY_URL}/v1/messages` `{model,max_tokens:4000,system,messages}` Bearer key, 120s timeout; non-2xx -> ModelUnavailable "The model did not answer (HTTP n). Try again."; text = first `type:'text'` content part |
| `BAUHERR_E2E_FAKE_FORGE=1` | same | swaps in `fake-retro-model` (guarded by `assertFakeAllowed`) |
| public URL (`lib/oidc publicUrl()`) | releases/actions.ts | `notesLink = {publicUrl}/releases?product={id}#notes` |
| cron | jobs/index.ts:134 | `0 * * * * *` for advance-releases |
| skill file | `skills/retro.md` | system prompt of retro conversation (content, not in scope) |
| consts | see 3.x | 2 min lease, 30 min deploy, 20 versions, 4/3/4000/300/20000 limits |

## 6. Coupling to replace

- Payload: `Payload`/`payload.db.drizzle.execute(sql...)` everywhere (drizzle raw SQL; `sql.join`, `FOR UPDATE`, jsonb ops `@>`, `jsonb_array_elements`); `payload.db.drizzle.transaction`; `TaskConfig` (job.ts) -> tokio interval/cron task with single-flight; `payload.findByID` (workspace gateway key, in app layer).
- Next.js: all callers are server actions + RSC pages with `revalidatePath`, `notFound()`, `redirect` (releases refusal passes message in query `refused=`). Port to JSON endpoints; `ReleaseRefused` -> 4xx with message.
- Client-shared TS (stays in SPA unless served via API): `applyChange`, `undecidedCount`, `forgeText`, `nothingVisible`, `AREA_NAMES`, `compareVersions`, schema types (`Outcome`, `Opening`, `Proposal`, `Decision`, `NoteItem`, `ReleasesView`, `ReleasePanel`, `RunView`, `LiveVersion`, `MergedTicket`, `PastVersion`, `Bump`). `OutcomeChange.tsx` previews with `applyChange` client-side: either re-implement in TS (keep identical) or expose preview endpoint.
- zod parsing of every DB row -> serde structs; `z.coerce.number()` implies numeric columns may arrive as strings (`numeric` -> use `i64`/`f64`/`Decimal`; `internal_count`, `cost_usd` are `numeric`).
- `crypto.randomUUID` (note ids) -> `uuid`.
- Date handling: ISO strings produced via `toISOString()` (ms precision, `Z`); keep format for UI and JSON.
- Other areas used: `decide.ts mayDecide`, `memory*.ts`, `forge/{reader,writer,errors,limits,write-store}.ts` (`ForgeWriter.openIssue/draftRelease/startDeploy/publishRelease/commentOnTicket`, `ProductObserving`, `holdOfProduct`), `readiness/{checks,load,view,last-check,release-facts}.ts`, `views/{insights (median), sql (scope,list)}.ts`, `requests/markdown.ts inertBlock`, `conn.ts inLockedProduct`, `lib/connection.ts connectionInput`, `mirror/source-store.ts SourceRow`, `@bauherr/adapters` `Forge` (listTags, releaseByTag, listReleases, tagSha, getCommitDate, latestDeployment, listChecks, getFile, commitEndpoint, getRepository).
- Reverse: `RetroModel`/`ChatTurn` used by refine/steer/requests turns; `liveVersionOf` by request-story; `refreshReleaseState` by readiness refresh.

## 7. Reduce candidates

| Item | Evidence | Confidence |
|---|---|---|
| Naming: `RetroModel`/`ModelUnavailable`/`ModelNotConnected` live in retro but are the shared LLM seam (refine, steer, requests import them) | grep: 3 other core importers + 4 app libs | high (move to a `llm` module) |
| `insights/figures` `findingsSpec/Standards/Security` + `AXES` + `findings` per ticket (SQL on `data->'findings'`) | not in `SHOWN_FIGURES`; only appear via far-off figure computation and tests; no UI consumer in scope | medium (keep only if far-off on findings has a consumer) |
| `rangeFigures` separate from `rangeReport` | only caller is `rangeReport` (+test) | medium (merge) |
| `loadTickets` runs 3 queries then recomputes `acceptedAt` in app; double filter by SQL window and `doneAt` window | figures.ts:111-137 | low (needed since last-accept/sent-back logic) |
| `rangePreview` and `buildOpening` both compute accepted/runs/questions counts | opening.ts:50-63 vs 76-83 | medium (one helper) |
| `RangeInput` variants `since`, `lastRelease`, `{from,to}` | `since` used by retro-range.ts default; `lastRelease` / `tag` only through UI? `retro-range.ts` never produces `lastRelease` | medium (`lastRelease` input has no producer outside tests: grep `lastRelease` in src) |
| `Outcome.tickets[].repo === 'product'` vs `'factory'` plus level `ticket` with `change` refine | schema.ts:37 | low |
| `retro/history.ts INSTRUCTION_FILES` silent catch swallowing errors | history.ts:76 | low (behaviour; keep but log) |
| `retro/outcome.ts` `previous()` flatMap-spread to find change by id | micro | low |
| `ReleaseReady.tags`, `.sha`, `.since`, `.merged` partially overlapping with `tickets` | ready.ts:37 | low |
| `run-store readRun` vs `readRunIn`, `runByVersion`, `usedVersions`, `unfinishedVersions`, `doneRuns`, `openRun` (7 near-identical SELECTs on same table) | run-store.ts | medium (one query + filter in Rust) |
| `releases/view.ts` exports `sourceOf` used by ready.ts (misplaced), `partition` duplicated semantics with `readyToRelease` post-filtering | view.ts:780 | medium |
| `notes.ts` `TicketFacts` name clashes with insights `TicketFacts` | both exported | low (rename only) |
| `limitNotes` complexity (claim/cut/pool) exists to repair LLM answers; `plainNotes` is deterministic | notes.ts:130-185; tests f1-f5 | low (behaviour pinned by tests) |
| `release_state.versions[].notes` (20 KB each x20) stored in jsonb per source | state.ts:640 | low |
| `answerRelease` silently no-ops for wrong state / unknown option | run.ts:565 | low |
| `getRepository` called each tick in `deploy` only to build pipelines link | run.ts:455 | low |
| `ticket_sources` lookup `ORDER BY id LIMIT 1` repeated 5 times (`sourceOf`, `placeOf`, `holdOfProduct`, `factoryTarget`, `loadFacts`) | grep | medium (a product has one source in practice? confirm) |

## 8. Tests that pin behaviour (checklist for port)

`apps/server/tests/`:
- `retro-changes.test.ts` (pure): applyChange replaces `remove` line; appends at section end when no remove; adds missing section at end and adds line when remove target gone; applyKept only kept; undecidedCount counts changes+tickets; parseReply extracts JSON from surrounding text; refuses non-reply and document proposal without change.
- `core/retro-flow.test.ts`: start without model call; second start returns same Retro; new Retro after previous has opening; opening writes first message once however often prepared; opening has figures, far-off ticket, proposal with evidence; accepted proposals + agreed points collected; unknown proposal refused; apply saves exact edited text as `retro` document version that next Build run gets; undecided blocks apply with message; factory change needs Admin and nothing written otherwise; tickets opened once on right repo even if apply re-pressed after error; dropped ticket opens nothing.
- `ui/retro-outcome.test.ts` (UI, SPA-side): Apply disabled while undecided with count; one primary action; enable when decided; edit counts as undecided until saved; keep/discard sent to server; Admin-only message for Factory; ticket names repo and shows error.
- `core/insights-figures.test.ts`: figures match hand count for 6 tickets; all products when none given; each figure with previous; first range has no previous; empty range no comparison; report marks no ticket in sample (deterministic); marks 6-verify-round ticket and far-above figures; 100 tickets < 1 s.
- `core/insights-outliers.test.ts`: six-vs-one verify rounds marked; stable; <3 others not judged; far off = > 2x median of earlier; earlier must be >0; names far-off figures.
- `core/insights-range.test.ts`: two dates -> same length before; refuses from>=to; `since` runs to now; tag date; lastRelease = highest tag date; fails without tag/date; semver ordering release above prereleases.
- `core/insights-auto-accept.test.ts`: counts auto-accepted (`ticket.done-elsewhere`) and later sent-back.
- (`insights-view`, `insights-model-cost`: cover `views/insights`, OUT of scope; they share `median`.)
- `core/release-version.test.ts`: breaking=major, capability=minor, fixes=patch; raises highest; breaking below 1.0 = next minor; keeps `v` prefix, rc finishes as own version; never an existing tag; base on last real release; no proposal without last version; refuses existing/malformed/pre-release.
- `core/release-notes.test.ts`: visible only, internal counted, "nothing visible" text; limits on over-long model output + every item has an area; fix naming a feature of same release stays out of Fixed; fallback plain list on throw/junk/empty; forge text format (emoji per section and area, bold titles, final link); neutralises mentions/closing keywords/links/HTML; f1 edits of tickets that left release dropped, added items of earlier release dropped; f2 titles >= 2 words; f4 section follows ticket type; f5 ticket cut from mixed item gets own item.
- `core/release-notes-store.test.ts`: edited/added/removed items survive rewrite; internal-only stores nothing visible and counts; f2 edited title <2 words rejected; f3 repo-qualified reference does not fold; f1 added item does not carry to next release.
- `core/release-run.test.ts` (+ `release-harness.ts`): proposes version, no refusal when ready; steps tag, deploy, check, publish, tell in order once; no second tag/release/deploy/comment on re-run after any step; no second deploy if visible on forge; failing production deploy stops, draft stays, asks; check fails when production shows no commit, `release-fixed-later` abandons; refuses with release gaps / nothing merged / existing or malformed version; only tags, drafts, starts workflow, publishes, reads (never builds or deploys); deploy started once per version even if step failed after start; other workspace/product cannot answer; finished release counts as last at once.
- `core/release-since.test.ts`: counts since last real release, ignores release candidates; notes written at press for every change, owner edits kept; proposes unused version after fixed version chosen, refuses used; release page reads stored state without forge call; after give-up keeps last real release and never reproposes version; patch for behaviour-changing fix, major only on explicit breaking signal; PR title `!:` breaking; after notes published only check-again and giving up refused; published release counts as last, tickets marked on check-again.
- `core/releases-page.test.ts`: shows production, staging, change count, past versions from stored facts; only changes merged after tag without release, marks not-yet-accepted; highest version with >20 tags; oldest listed version counts from next older, not beginning.
- `core/releases-check.test.ts`: no check/releases for never-checked repo; failed check keeps time+error, success clears error.
- `ui/releases-page.test.ts` (SPA-side): production/staging text; notes link only if notes exist; proposed version with commit or refusal reason; steps with forge link and question on failure; Admin sees error + "Check now"; member sees never-ran and no button; checked time without error.
- Also touching: `core/request-story.test.ts` (liveVersionOf), `core/refine-flow.test.ts` (RetroModel), `tests/product-owner-guard-*` (partition grep hit is unrelated word).
- No dedicated e2e found for retro/releases (grep `e2e`, `tests/e2e` empty; fake path via `BAUHERR_E2E_FAKE_FORGE`).

## 9. Gotchas and open questions

1. Idempotency is persistence-ordered, not transactional: apply writes after each doc/ticket; run saves after each step; deploy `started` flag persisted BEFORE continuing. Port must keep exact "persist after each side effect".
2. `applyRetro` returns early when already `applied` BEFORE auth check (any workspace member route). Intentional? Keep.
3. `sendMessage`/`prepareOpening` have no state guard and no concurrency guard (two concurrent sendMessage interleave messages). Only the first message is serialized.
4. `buildOutcome` merges via `{...fresh, ...previous}`: previous `add/title/section/remove` win over a newer proposal revision with the same id.
5. `retros.agreed` can contain ids whose proposals vanished; `buildOutcome` drops them silently (`flatMap`).
6. `retro_messages.retro_id` FK is `ON DELETE set null` but column NOT NULL (migration contradiction); `retros.workspace_id` nullable column but always set. Decide in new schema.
7. `advanceRunning` aborts the whole tick on first non-observing exception; a thrown error leaves claim released via `finally`. `holdOfProduct` skips (rate limit/observing hold) without error.
8. `wait` timeout measured from `deploy` step `at` (finish time of deploy step), which is set only when deploy is marked done; a failed-then-retried deploy step resets the clock.
9. `answerRelease('check-again')` keeps `link`/`at` of failed step; resets only status/detail.
10. `startRelease` writes the UNRELEASED notes row before creating the run; a refused create (race) leaves regenerated notes behind.
11. `unreleased` notes are copied to the version row at run creation and deleted at `tell`; `ON CONFLICT DO NOTHING` so a re-created (abandoned then restarted) version keeps old notes copy.
12. `product_releases` has no DB uniqueness for (product, version) or single open run; guarantee is the product row lock + check in txn. Port: add partial unique index (open states) and unique `(product_id,version)` where state != abandoned (abandoned versions can be re-started: lookup picks any row; define "latest").
13. Lease (`claimed_at`, 2 min) is the only multi-worker guard; a tick longer than 2 min can double-run. Rust: use `SELECT ... FOR UPDATE SKIP LOCKED` or advisory lock and keep a heartbeat.
14. Numeric columns come back as strings from pg; counts use `z.coerce`. `retros.created_by` is a string person id.
15. LLM seam: Chat-Completions-like `/v1/messages` Anthropic shape via gateway, not the Agent SDK. Port needs HTTP client with 120 s timeout; no streaming.
16. `parseReply` first `{` to last `}`; retry only on schema failure, not HTTP error.
17. `ticketTitles`/`ticketNotes` use `IN (...)` lists built per call; use `= ANY($1)`.
18. Time: all comparisons are ms-precision JS Dates; half-open `[from,to)`; `mergedAt > lastAt` strict. Postgres timestamps are `timestamp(3)`; keep `timestamptz(3)`.
19. `releases/state.ts` `olderAt` is the date of version #21 (window lower bound for oldest listed version).
20. Open: should `lastRelease`/`since` range types survive (UI produces only `tag`,`dates`,`since`)? Should findings figures be dropped? Is one `ticket_sources` row per product guaranteed (affects 5 `LIMIT 1` queries)? Should client-side `applyChange` be served by API to avoid TS/Rust drift? Data import: existing jsonb shapes (`retros.opening/outcome`, `product_releases.steps`, `release_notes.items`) are stable and can be imported as-is if the Rust structs keep field names (camelCase inside jsonb, snake_case columns).
