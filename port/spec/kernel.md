# Spec: kernel (apps/server/src/core top level + hooks, steer, conversations, attachments, alerts, lean.ts)

All paths relative to `apps/server/src/` unless noted. Source of truth for line refs: the TS files.

## 1. Purpose and inventory

Purpose: a per-ticket ("record") lifecycle driven by an append-only event log. `fold(events)` -> `State`; `next(record,state,config,blockers)` -> one `Step`; `advance` executes steps (enqueue runs, raise cards, merge, emit events) until it stops; `decide`/`submit`/`archive`/`stop`/`ask` are the only writers of owner/agent events; `effects` mirrors outcomes to the forge. Satellites: webhook intake, owner steering chat, conversation/attachment storage, alert intake, cost attribution, memory documents.

| Path | Lines | Role |
|---|---|---|
| core/events.ts | 175 | zod event catalogue (`AppEvent`), `parseEvent`, STAGES, ACTORS, WRITE_KINDS, Deferred, AutoAccepted |
| core/state.ts | 77 | `State` type, `initialState` |
| core/fold.ts | 317 | pure reducers, `fold`, `reduce` |
| core/lifecycle.ts | 209 | `Config`, `Step`, `next` rule list, `briefGate`, `canGoBack`, `canArchive`, `fingerprint`, `foldOptions` |
| core/decisions.ts | 188 | owner decision table `DECISIONS`, option constants, `agentEntry`, `withComment` |
| core/decide.ts | 268 | `decide` (owner answers a card), `Person`, `mayDecide`, errors, `droppedOf`, `notPlanned` |
| core/engine.ts | 257 | `advance`, `AdvanceDeps`, run/card/merge/wait/done step handlers, projection |
| core/effects.ts | 168 | `runEffects` forge write-through, deferral/hold handling, `mirrorItem` |
| core/deferred.ts | 78 | `sendDeferred`, `sendHeld` replay of deferred forge writes |
| core/submit.ts | 193 | `submit`, `releaseRun`, `failRun`, `expireRuns` |
| core/ask.ts | 71 | `askOwner` (agent question), `parkOnNeed` |
| core/stop.ts | 42 | `stopRun`, `restartRun` |
| core/archive.ts | 73 | `archive`, `discard`, `restore` |
| core/gate.ts | 151 | verify/review result gate rules |
| core/gate-facts.ts | 71 | `loadGateFacts` (DB facts for gate) |
| core/result-gate.ts | 20 | `gateResult` before Result card (parts wait, auto-accept) |
| core/auto-accept.ts | 144 | auto-accept rules + facts loader + event writer |
| core/answers.ts | 65 | answers to open Brief decisions |
| core/review-result.ts / verify-result.ts | 12 / 28 | zod result schemas for reviewer / verifier |
| core/module.ts | 59 | `LifecycleModule`, `Effect`, `Problem`, `defineModule`, `moduleKey` |
| core/conn.ts | 16 | `Conn`, `inLockedRecord` (row lock `records FOR UPDATE`), `inLockedProduct` |
| core/cost.ts / cost-store.ts | 98 / 176 | gateway request -> run attribution; measure jobs |
| core/deploy.ts | 29 | deploy helpers, `namesOf`, check-name constants |
| core/memory.ts / memory-sections.ts / memory-documents.ts | 32 / 27 / 122 | memory document scopes, section parsing, versioned storage |
| core/instruction-files.ts | 31 | reach/warning classification of repo instruction files (view helper) |
| core/collections.ts | 214 | Payload collection definitions (= the table layout) |
| core/caps.ts, limits.ts, conflict-note.ts | 1, 1, 3 | constants / text |
| core/expire-task.ts, jobs.ts | 16, 45 | Payload task wrappers (expire-runs, sync-mirror, mirror-item) |
| core/hooks/{queue,receive,reduce,store,verify}.ts | 10,61,123,48,13 | forge webhook intake |
| core/steer/{context,intent,reply,store,turn}.ts | 62,106,29,21,60 | owner chat -> intent (LLM) |
| core/conversations/{store,files,limits}.ts | 179,35,5 | chat messages + files |
| core/attachments/{store,image,pairs,body}.ts | 161,62,61,18 | run image/mockup uploads, before/after pairs |
| core/alerts/{parse,receive,route,store,text,limit}.ts | 91,79,79,67,24,16 | production alert intake |
| lean.ts | 40 | module registry `MODULES`, skill/tier loader from pack dir |

## 2. Public surface

### 2.1 Pure kernel (port 1:1, no IO)

| Item | Signature / behaviour |
|---|---|
| `parseEvent({type,data}) -> AppEvent` | zod discriminated union; throws on unknown type or bad data (appendEvent validates on write, readEvents validates on read: a stored event that no longer parses breaks the record) |
| `fold(events, opts{requiredChecks?, deployChecks?}) -> State` | `events.reduce(reduce, initialState())`; default opts `{}` means requiredChecks undefined = treated as true (checks 'pending') |
| `reduce(state,event,opts)` | skips (returns state unchanged, `last` NOT updated): `request.commented`, `run.comments.delivered`, `brief.refined`, `brief.refine-failed`, any `forge.write.*`, `production.approved`, `production.held`, `question.asked` with reason `production`. Else first reducer in order `[intake, runs, owner, brief, patch, updated, verify, ship, questions]` returning non-null wins; result gets `last = event.type`. Event handled by none: state unchanged but `last` set |
| `next(record,state,config,blockers=[]) -> Step` | first non-null of RULES in order (see 3.3), fallback `{kind:'done'}` |
| `briefGate(record,{riskAreas}) -> BriefReason\|null` | first matching GATES entry (3.4) |
| `canGoBack(state)` | `(stage in build,verify) && !merged && closed===null` |
| `canArchive(state)` | `closed===null && !merged && stage in intake,brief,build,verify` |
| `blockedReason(blockers)` | `null` if empty else `;`-joined: open `Waiting for #n`, discarded `#n was discarded`, closed `#n was closed without a merge` |
| `fingerprint(value)` | sha256 hex of JSON with object keys sorted recursively (arrays keep order). Used as run fingerprint over `{stage, version, note}` |
| `foldOptions(config)` | `{requiredChecks, deployChecks}` from Config |
| `gate(GateInput)`, `reviewGate(ReviewGateInput) -> {accepted:true}\|{accepted:false,refusals:Problem[]}` | rule lists 3.9 |
| `autoAcceptedOf(facts) -> AutoAccepted\|null`, `isEarlyBlocked` | rules 3.10 |
| `answersProblem(record,answers,own)` | validation of Brief answers, 3.8 |
| `droppedOf(decision, record) -> string[]` | validation of `drop-criteria` ids; throws `InvalidDecision` |
| `questionKey(text)` | `lowercase, collapse \s+ to ' ', trim` |
| `withVerifyExits(options, repeated)` | `repeated ? [...VERIFY_EXITS,...options] : [...options,...VERIFY_EXITS]`, VERIFY_EXITS=`['drop-criteria','accept-anyway']` |
| `verifyRoundsOptions(repeated)` | `repeated ? ['drop-criteria','accept-anyway','one-more-round','discard'] : ['one-more-round','accept-anyway','drop-criteria','discard']` (note: repeated order is VERIFY_EXITS first) |
| gate helpers `pairsOf, pairProblems, screenOf` | 3.12 |
| `splitModel, attribute, outsideRuns` | cost, 3.13 |
| `parseAlerts, severityOf, fingerprintHash`, `reduceGithub/reduceGitlab`, `verifyGithub/verifyGitlab`, `parseReply`, `intentOf`, `contextOf/systemOf`, `turnsOf`, `partsFor/sectionsOf`, `reachOf/warningsOf`, `imageTypeOf/attachmentTypeOf`, `checkedFile` | pure helpers, see sections 3.14-3.18 |

### 2.2 IO entry points (callers: `app/*` server actions/routes, `jobs/*`, `run/mcp/*`)

All take `deps: AdvanceDeps = {payload, configFor(recordId)->Config, now:Date, merge: MergeFn, mayStart?, forge?: ForgePort}`.

| Fn | Callers | Behaviour | Reads/writes | Network |
|---|---|---|---|---|
| `advance(recordId,deps)` | every writer below; jobs | loop <= `MAX_ADVANCE_STEPS=10` of {readRecord, readEvents, fold, blockersOf, `next`, handle step}; stops on `stop`. If the stopping iteration's state was `merged || closed!==null`, then re-advances records that are blocked-by it, stacked on it, or epics waiting on it (recursive) | see 3.2 | forge via effects/merge |
| `decide(recordId, person, decision, deps)` | tickets/actions.ts, refine-actions.ts, seed script, tests | owner answers the currently asked card. In one locked tx: auth, fold, compute asked key, validate, append events (actor `owner`, actorId person.id), drop criteria, release live runs if `entry.endsRun`, store answers, prune relations. After tx: `advance`, `createKept(relations)`, `runEffects`, `resumeParked` if approving a backlog Brief | records, events, stage_runs, relations | forge writes (close/question/review/reopen) |
| `archive/discard(recordId,person,deps,note?)`, `restore` | tickets actions | 3.7 | events | forge close+question / reopen |
| `stopRun`, `restartRun` | run-actions.ts | 3.7 | events, stage_runs | none |
| `submit(runId,token,rawResult,deps) -> {status:'accepted'}\|{status:'retry'\|'failed',problems}` | run/mcp/finish.ts, jobs/runner/work.ts | 3.6 | | forge effects |
| `releaseRun(runId,token,deps,need?)` | mcp finish/next-work, runner | no `need`: release lease, append `run.released` (actor factory), advance. With `need`: `parkOnNeed` -> question reason `parked` | | |
| `failRun(runId,token,reason,deps)` | runner | reason `trim().slice(0,300) \|\| 'the run failed'`; run `failed`, append `run.failed`, advance | | |
| `expireRuns(deps) -> Expired[]` | expire-task (cron `0 * * * * *`) | `expire()` leases (status `expired`, error `no heartbeat for 30 minutes`), append `run.expired` per run (reason EXPIRY_REASON), advance each distinct record | | |
| `askOwner(runId,token,{text,options,suggestion?},deps)` | mcp/ask.ts | validate suggestion, then release lease + append `question.asked` (actor agent, reason `agent`) + `run.released` (actor factory) in one tx, advance | | |
| `runEffects(deps,recordId,effects)` | engine, decide, submit, archive, deferred, requests | 3.5 | | forge writer |
| `sendDeferred(deps, productId)` | settings state-action (product set to active) | replays pending deferred writes, advances live records, refreshes status comment on records whose Brief was approved | | forge |
| `sendHeld(deps)` | jobs/intake.ts | replays deferred writes marked `held` for active products with no connection paused | | forge |
| `lifecycleConfig(payload,recordId)` (jobs/engine-deps.ts, out of scope but defines `Config`) | | 5 | | |
| `mirrorItem(payload,stored,kind,number) -> id\|null` | engine, requests/issue-comment | lookup `mirror_items` | | |
| `loadGateFacts`, `gateResult`, `autoAcceptFor`, `recordAutoAccept` | submit / engine | 3.9/3.10 | | |
| `receiveDelivery(payload,connection,headers,raw,now) -> 202\|401` | api/hooks/[connection]/route.ts | 3.14 | | |
| `handleAlert(payload,deps,product,req,now) -> Response` | api/alerts/[product]/route.ts | 3.17 | | forge openIssue/commentOnIssue |
| `steerTurn(payload,{model},{workspace,recordId,text}) -> SteerOutcome` | inbox/steer.ts | 3.15 | conversations | LLM `model(workspace,system,turns)` |
| conversation store fns, attachment store fns | api routes/pages | 3.16 / 3.12 | | |
| `measureRuns(payload,read,now)`, `measureOutsideRuns`, `outsideCost` | jobs/measure-cost.ts, insights view | 3.13 | | gateway request log `read(RequestQuery)` |
| memory document fns | memory page, run/context.ts, retro | 3.18 | | |
| `MODULES`, `skillFor`, `tierFor`, `retroSkill`, `requestSkill` (lean.ts) | jobs/runner/deps.ts, retro/request wiring | 3.19 | pack dir files | |

## 3. State machines and invariants

### 3.1 Vocabulary
- STAGES: `intake, brief, build, verify, ship, done`. ACTORS: `owner, factory, agent, reporter`.
- Roles: `builder, reviewer, verifier`. `moduleKey(stage,role) = role==='reviewer' ? 'review' : stage`. Module registry keys: intake, brief, build, review, verify (`ship` has none -> `ModuleMissing`).
- WaitingOn (projection, `records.waiting_on`): `owner, agents, reporter, author, nobody`. Step.wait.on -> WaitingOn: reporter->reporter, run->agents, checks->agents, deploy->agents, owner->owner, author->author, nobody->nobody. `holding()`: if `state.stage==='done'` force `nobody`.
- WRITE_KINDS (forge write kinds): `stage-label, status-comment, question, merge, close, pull-request, review, reopen, relation-add, relation-remove, comment, update-branch`.
- CloseReason (adapters): used values `completed`, `not_planned`, `duplicate`.
- SUGGESTED_CHOICES: `drop-criteria, accept-anyway, back-to-brief`.

### 3.2 Event catalogue (type -> data) and fold effect

State fields (initial): stage `intake`, closed null, card null, run null, reporter `{rounds:0,waiting:false,reminded:false}`, verifyRounds 0, extraRounds 0, failedRuns 0, mergeRefused false, brief `'none'`(none|submitted|approved), returned false, rewriting false, failure null, asked [], adopted false, waitingAuthor false, patch null `{id,pr,headSha}`, reviewed null (patchId), conflict null `{patchId,base}`, alreadyDone null `{by,evidence}`, checks `'none'`(none|pending|passed|failed), verdict null `{patchId,headSha}`, overridden false, merged false, sentBackAfterMerge false, mergeSha null, deployed false, deployStalled null `{reason:'failed'|'overdue',checks[]}`, accepted false, note null, blockedReason null, last null.

Helpers: `enter(s,stage)` = same stage -> unchanged; else `{stage, failedRuns:0, mergeRefused:false}`. `endRun(s,runId)` = clear `run` only if `run.runId===runId`. `submitted(s,runId)` = endRun + `failedRuns:0, mergeRefused:false, failure:null`. `endIntakeRun(s)` = if `run.stage==='intake'` then `submitted(s, run.runId)`.

| Event (data) | Fold |
|---|---|
| `intake.accepted {}` | `enter(endIntakeRun,'brief')` |
| `intake.asked {round>0}` | endIntakeRun; `reporter={rounds:round,waiting:true,reminded:false}` |
| `intake.disputed {}` | endIntakeRun |
| `reporter.reminded` | `reporter.reminded=true` |
| `reporter.replied`, `reporter.silent` | `reporter.waiting=false` |
| `intake.closed {reason: duplicate\|not-planned\|not-a-bug\|answered}` | `closed=reason` (stage unchanged) |
| `run.started {stage,runId,fingerprint}` | `run=data`, `note=null` |
| `run.failed {stage,runId,reason}`, `run.expired {...}` | endRun(runId); `failedRuns+1`; `mergeRefused ||= runId==='merge'`; `failure = reason if stage==='brief' else keep` |
| `run.released {stage,runId}` | endRun(runId) |
| `owner.note {note}` | `note=note` |
| `ticket.closed {reason: discarded\|closed-on-forge\|archived, note?}` | `closed=reason` |
| `ticket.restored` | only if `closed` in archived/closed-on-forge: `closed=null, card=null, run=null, failedRuns=0, mergeRefused=false, sentBackAfterMerge=false`; else no-op (stage kept) |
| `ticket.done-elsewhere` | `enter(done)` |
| `ticket.blocked {reason\|null}` | `blockedReason=reason` |
| `brief.submitted {runId}` | `submitted(runId)`; `brief='submitted'`, `rewriting=false` |
| `brief.approved {by: owner\|rule}` | `enter(adopted ? 'verify' : 'build')`; `brief='approved'`, `returned=false` |
| `brief.changes-requested {note}` | if `brief==='approved'` -> backToBrief: `enter(brief)`, brief='submitted', returned=true, card=null, run=null, verifyRounds=0, extraRounds=0, rewriting=true, failure=null, note. Else `note, rewriting=true, failure=null` |
| `brief.discarded` | `closed='discarded'` |
| `build.submitted {runId,patchId,headSha,pr}` | rebuilt: submitted(runId); merged=false, mergeSha=null, deployed=false, deployStalled=null, accepted=false, overridden=false; `enter(verify)`; patch={id:patchId,pr,headSha}, reviewed=null, conflict=null, checks=(requiredChecks===false?'none':'pending'), verdict=null |
| `build.already-done {runId,by,evidence}` | submitted(runId); `alreadyDone={by,evidence}` |
| `pull.adopted {pr,headSha,patchId}` | stage = (intake or brief) ? 'brief' : 'verify'; adopted=true, waitingAuthor=false, patch, reviewed=null, conflict=null, checks per option, verdict=null, accepted=false, overridden=false |
| `pull.conflicted {patchId,base}` | ignored unless `patch.id===patchId`; conflict=data, reviewed=null, verdict=null, accepted=false; if adopted: `enter(verify)`+waitingAuthor=true else `enter(build)`+note=conflictNote(base) |
| `pull.updated {patchId,headSha}` | ignored unless patch.id match; patch.headSha=new; verdict.headSha updated if verdict; checks per option (pending/none) |
| `checks.finished {patchId,passed}` | ignored unless patch.id match; `checks = passed?'passed':'failed'` |
| `review.submitted {runId,patchId,headSha,findings>=0}` | submitted(runId); `reviewed=patchId` |
| `verify.passed {runId,patchId,headSha}` | `enter(submitted(runId),'ship')`; verdict={patchId,headSha}; waitingAuthor=false |
| `verify.overridden {patchId,headSha}` | ignored unless patch.id match; failedRuns=0, mergeRefused=false, `enter(ship)`, verdict, overridden=true, waitingAuthor=false |
| `verify.changes {runId,patchId}` | submitted(runId), verifyRounds+1, verdict=null; adopted ? waitingAuthor=true : `enter(build)` |
| `ship.merged {sha}` | not adopted: `merged=true, mergeSha=sha` (stage unchanged); adopted: `enter(ship)` if stage==='verify', merged=true, mergeSha, then `finished` |
| `ship.deployed` | `deployed=true, deployStalled=null`; if adopted -> `finished` |
| `ship.deploy-stalled {reason: failed\|overdue, checks[]}` | `deployStalled={reason,checks}` |
| `result.accepted {auto?}` | `accepted=true, sentBackAfterMerge=false` then `finished` |
| `result.sent-back {note}` | `sentBackAfterMerge ||= merged`. not adopted: `enter(build)`, accepted=false, note. adopted+merged: `enter(build)`, adopted=false, accepted=false, verdict=null, note. adopted+not merged: `enter(verify)`, accepted=false, verdict=null, waitingAuthor=true, note |
| `criteria.dropped {criteria[],note}` | NO fold effect (record patched elsewhere, `dropCriteria`) |
| `question.asked {reason,options(2..4),text?(<=200),suggestion?}` | `key=questionKey(text)`; `asked=[...asked,key]` if text; `card={card:'question',reason,options,text?,suggestion?}`; if `reason==='agent' && stage==='verify' && patch!==null`: options = `withVerifyExits(options, key already in asked-before-this)` |
| `question.answered {option}` | if `option==='drop-criteria' && card.reason==='verify-rounds'`: `enter(verify)`, verifyRounds=max(0,v-1), waitingAuthor=false. Always: card=null, failure=null, alreadyDone=null, deployStalled=null, failedRuns=0, mergeRefused=false, `extraRounds += option==='one-more-round'?1:0` |
| `request.commented {messageId,author,role: product-owner\|bauherr,text,files}`, `run.comments.delivered {runId,through,count}`, `brief.refined {...}`, `brief.refine-failed {...}` | ignored by fold |
| `forge.write.started/done {kind,target{repo,number}}`, `forge.write.failed {...,reason}`, `forge.write.deferred` (Deferred) | ignored by fold; used by effects/deferred/status |
| `production.approved`, `production.held` | retired: parse OK, ignored by fold (replay test) |
| `verify.overridden`, `reporter.silent` etc | see above |

`finished(s)` = `accepted && shipped(s) ? enter(done) : s`. `shipped(s) = !adopted || (merged && (options.deployChecks!==true || deployed))`.
Non-adopted flow: stage reaches `done` only via `result.accepted` -> finished (shipped true), or `ticket.done-elsewhere`; `ship.deployed` for non-adopted only sets flag.

Note: `intake.closed`, `ticket.closed`, `brief.discarded` do NOT change stage; "closed" is the terminal marker; `closed!==null || stage==='done'` => `done` step.

`question.asked` extra shapes: refine events carry `from: {kind answer|own|pin, text, decisionId?, ref?, pin?{n,attachment,x 0..100,y 0..100}}`, `status ask|done|rewrite`, `topics[]`, `refs[]`, `marks[]`, `changes[]`, `asked?`, `mockup?` (refine area owns `refSchema`, `markSchema`).

### 3.3 `next` rules (order is the contract)

1. `closed`: `closed!==null || stage==='done'` -> `done`
2. `cardOpen`: `card` -> `wait(owner)`
3. `runLive`: `run` -> `wait(run)`
4. `blocked` (only stage `build`): `reason=blockedReason(blockers)`; if `reason===state.blockedReason` -> (reason null ? continue : `wait(nobody)`); else `emit ticket.blocked {reason}`
5. `briefFailed`: `stage==='brief' && rewriting && failure!==null` -> question `brief-failed` options `['retry-brief','discard']` text `Brief rewrite failed: ${failure}` sliced to 200
6. `mergeRefused` -> question `failed-runs` `['check-again','discard']`
7. `failedRuns`: `failedRuns >= caps.failedRuns` -> question `failed-runs` `['retry','retry-with-guidance','discard']`
8. `intake` (stage intake): `reporter.waiting` -> `wait(reporter)`; `last==='reporter.silent' && reporter.rounds>=caps.reporterRounds` -> question `reporter-silent` `['close','ask-again','accept']`; `last==='intake.disputed'` -> question `disputed` `['not-a-bug','accept','ask-again']`; else `run(intake,builder)`
9. `brief` (stage brief): `brief==='none' || note!==null || rewriting` -> `run(brief,builder)`; `reason = briefGate ?? (returned?'sent-back':null)`; null -> `emit brief.approved {by:'rule'}`; else `card brief {reason, options:[]}`
10. `build` (stage build): `verifyRounds >= caps.verifyRounds + extraRounds` -> question `verify-rounds` `verifyRoundsOptions(extraRounds>0)`; else `run(build,builder)`
11. `author` (stage verify, waitingAuthor): same verify-rounds check; else `wait(author)`
12. `verify` (stage verify): `reviewed !== (patch?.id ?? null)` -> `run(verify,reviewer)`; `checks==='pending'` -> `wait(checks)`; else `run(verify,verifier)`
13. `ship` (stage ship): `adopted && !accepted` -> result card; `!merged && !overridden && checks==='pending'` -> `wait(checks)`; `merged ? afterMerge : effect(merge)`. `afterMerge`: `deployChecks && !deployed` -> (deployStalled ? question `deploy-stalled` `['check-again','continue']` : `wait(deploy)`); `!accepted` -> result card (`{card:'result',reason:'result',options:[]}`); else `done`
14. fallback `done`

Caps (caps.ts): `{verifyRounds:3, reporterRounds:2, failedRuns:2}` (CAPS exported also to UI).

### 3.4 Brief gate (priority order, first wins; reason names)
`open-decision`: any `record.decisions` with `answer===undefined || by==='owner'`; `one-way-door`: `risk.door==='one-way'`; `risk-area`: any `risk.areas` in `config.riskAreas`; `visible-change`: `record.visible`; `backlog`: `source.backlog && source.adopted===undefined`; `external-request`: `source.external && type==='change'`; `readiness`: `source.readiness!==undefined`. Plus `sent-back` (state.returned) appended after gates in `brief` rule. BriefReason also lists all 8.

### 3.5 Engine step handlers and projection
Per iteration: fresh `readRecord` + `readEvents` -> `fold(events, foldOptions(config))`; `ctx.seq = events.length`; `blockers = blockersOf(stored)`; `step = next(...)`; handle:
- `run`: `print = fingerprint({stage, version: stored.version, note: state.note})`. `startVerdict`: forge hold (`holdOfRecord`) -> `{ok:false, reason: held.message}` else `deps.mayStart?.(stored,stage)` (pacing) default ok. Not ok: `setParked(reason)`, `project('nobody', card null, stage=step.stage)`, stop. If `stage==='verify' && role==='reviewer'`, `bringUp(retarget=false)`; 'restart' -> repeat. Clear `parked` if set. `enqueue(recordId,{stage,role,fingerprint})` (idempotent: partial unique index on live runs; `created` false -> no event; existing run with other stage/fingerprint -> `RunConflict` thrown). `created` -> append `run.started {stage, runId:String(run.id), fingerprint}` (actor factory). `project(holding('agents'), null, stage)`; stop.
- `card`: if `card==='result'`, `resultGate`: `gateResult` -> `accepted` (auto-accept event recorded) => repeat; `raise` => clear parked, continue; `parts{reason}` => `setParked(reason)`, project nobody, stop. For `question` cards: append `question.asked {reason,options,text?}` (actor factory), `ctx.seq++`. `project(waiting 'owner', card{card,reason,options,text?})`; stop.
- `emit`: append event (actor factory); if `brief.approved`: `createKept(record.relations)` (creates proposed related tickets); repeat.
- `effect(merge)` = `mergeStep`: `stackBaseOf(patch.pr)`; base open -> `setParked("Waiting for #N to merge first")`, project nobody, stop; base exists -> `bringUp(retarget=true)` restart -> repeat. `attemptMerge`: no patch/verdict -> failure `no verified patch to merge`; forge hold -> `MergePending`; `deps.merge({recordId,source,pr,headSha: verdict.headSha}) -> {sha}` -> event `ship.merged {sha}`. Failures (`mergeFailure`): `MergePending` passthrough; `isFixableRefusal(error)` and `bringUp(false, moved=true)=='restart'` -> null (repeat); `holdForRecordError` (rate limit/outage) -> `MergePending(message)`; else event `run.failed {stage:'ship', runId:'merge', reason: message||'merge failed'}`. MergePending -> `setParked("Merge will be retried: <msg>")`, project `'agents'`, stop. Else clear parked, append result event if any, repeat.
- `wait`: project `holding(WAITING[on])`; card = state.card only for `owner`; stop.
- `done`: `releaseLive` runs; for each ended run whose id equals `state.run.runId` append `run.released`; project nobody; stop.
- `project(waitingOn, card, stage=state.stage)`: `setProjection {stage, waitingOn}`; if `stage !== stored.stage && (state.brief==='approved' || state.returned)`: `runEffects([{kind:'status'}])`; then `setCard(raised(card, ctx.seq))`. `raised`: null->null; if stored card equals new card ignoring `seq` (JSON compare) keep stored `seq` else `seq=ctx.seq`. (Port: use structural equality, not string equality.)
- `bringUp(retarget, moved)` (only if forge, patch, `!adopted`, mirror PR item known): `forge.updatePullRequestBranch(target, retarget)` errors swallowed -> null. `BranchUpdate` kinds: `current`, `updated{headSha}`, `conflicted{base}`. `current` becomes `updated` iff `moved && update.headSha !== patch.headSha`. `updated` -> append `pull.updated {patchId, headSha}`; `conflicted` -> append `pull.conflicted {patchId, base}` + status effect; both return 'restart' (loop repeat).
- Loop exit value `advanceOne` = `state.merged || state.closed !== null` of the stopping iteration, then cascades to dependents (`blockedByRecord`, `stackedOnRecord`, `waitingEpicsOf`) via recursive `advance`. After 10 iterations without stop returns false silently.
- `STATE seq` semantics: `records.card.seq` = events.length at raise; `decide` requires `decision.seq === stored.card?.seq ?? 0` and `decision.ask === askedOf(next(...))` (stale -> `StaleDecision`).

### 3.6 Run lifecycle (submit / release / fail / expire)
Run status strings: `queued, claimed, submitted, failed, expired` (+ released = back to queued? see run area; `release()` in run/leases). Lease `LEASE_MS = 30*60_000`, `EXPIRY_REASON = "no heartbeat for 30 minutes"`. `run.attempt` 0 = first try.
`submit` (all inside `inLockedRecord`): `authorize(run,token)` (hash compare, must be `claimed`); fold; if `state.closed!==null || (state.stage==='done' && run.stage!=='done')` -> `RecordClosed`; module lookup else `ModuleMissing`; `resultSchema.safeParse` failure -> `refuse`. `write`: `module.check?.(tx,run,data)` problems -> refuse; if `module.gated`: `loadGateFacts` + (`reviewer` ? `reviewGate(reviewResultSchema)` : `gate(verifyResultSchema)`) refusals -> refuse; `applyIn`: fold, `module.apply(record,data,run,{config,state}) -> {patch,events,effects?}`, `patchRecord(expectedVersion=stored.version, writes=module.writes, patch, by{stage,runId})` (optimistic version check; errors FieldNotWritable, InvalidPatch, StatusChangeNotAllowed, ProofRequired, CriteriaEditNotAllowed are turned into problems; others rethrown), append `applied.events` with actor `agent`. `refuse`: `attempt===0` -> `markRefused` (attempt=1, run stays claimed) return `{status:'retry',problems}`; else `finishRun failed (error=JSON problems)` + `run.failed {reason:'invalid-result'}` actor factory, return `failed`. Accept: `finishRun submitted {result}`. After tx: `runEffects(effects)`; unless status `retry`, `advance`. Zod -> problems: for `invalid_union` pick the branch whose shortest inner path is deepest, path joined by `.`.
`released()` event on `releaseRun`; `failRun` event `run.failed {stage,runId,reason}` actor factory; owner `stopRun` events `run.released` actor `owner`.
Idempotency: second submit of same run -> `authorize` rejects (not claimed). Concurrent submits: row lock serializes; exactly one passes (concurrency test).

### 3.7 Owner actions
`decide` (inside lock): `mayDecide(person, stored.workspace)` = `isBauherr({role})` and `person.workspaceIds.includes(workspace)` else `NotAllowedToDecide`. `asked = askedOf(next(record,state,config), state)`: card step -> `question:<reason>` for questions else card name (`brief`,`result`); `wait(owner)` -> `question:<state.card.reason>` or null; any other step -> `canGoBack(state) ? 'working' : null`. `assertAsking`: `asked===decision.ask && stored.card?.seq??0 === decision.seq` else `StaleDecision`. `choiceOf`: if `(asked in question:agent, question:stopped) && choice==='back-to-brief' && !canGoBack` -> none; non-agent asks -> `DECISIONS[asked][choice]`; agent ask: `VERIFY_EXITS` choices need `state.card.options` to include it; else `DECISIONS['question:agent'][choice] ?? agentEntry(card, choice)` (any listed option accepted: events `question.answered{choice}` + owner.note `Question: <text>\nAnswer: <choice>\n<note>`). Unknown choice -> `InvalidDecision`. Note: `needsNote` or provided note must satisfy `trim 1..NOTE_MAX(1000)`. `assertPartsFinished`: ask `result` choice `accept` needs `unfinishedParts(recordId)` empty. `answersOf`: only `brief`+`approve` take answers (else `InvalidDecision` if given). `keptRelations`: only `brief`+`approve` take `dropRelations` (indexes into `record.relations`, valid ints); kept = not dropped; if count differs -> `patchRecord relations` by `{stage:'brief',runId:'owner'}`. `droppedOf` for choice `drop-criteria` (ids distinct, active, not all, not empty); other choices must not carry criteria. Events: `entry.events({note,criteria,patchId,headSha,question})` then `withComment` (insert `owner.note` after first event when note given, entry not needsNote, not keepsNote). Append all with actor `owner`. `criteria.length>0`: `dropCriteria(recordId,ids,note)` then `passIfSettled` (if all criteria `met`, no live findings (status open|fixing and not followUp), `!record.visible`, stage verify and patch -> append `verify.passed {runId:'dropped-criteria',patchId,headSha}` actor owner, unless asked==='result'). `entry.endsRun` -> `releaseLive`. Answers stored via `storeAnswers`. Post-tx effects: `sentBackReview` (asked result + send-back: merged -> `reopen`; adopted patch -> `review{pr,body:note}`), `closedAsDone` (ask already-done + close-as-done -> question `Closing as already done by <by>: <evidence>` + close `completed`), `discarded` (choice `discard` and asked in DISCARDING = `brief, question:failed-runs, question:verify-rounds, question:brief-failed, question:stopped` -> `notPlanned('Discarded')`).

DECISIONS table (ask -> choice -> events; N = needs note):
- `brief`: approve -> `brief.approved{owner}`; request-changes (N) -> `brief.changes-requested{note}`; discard -> `brief.discarded`
- `result`: accept -> `result.accepted`; send-back (N) -> `result.sent-back{note}`; drop-criteria (keepsNote) -> `criteria.dropped`
- `question:brief-failed`: retry-brief -> answered; discard -> answered + `ticket.closed{discarded}`
- `question:failed-runs`: retry, check-again -> answered; retry-with-guidance (N) -> answered + `owner.note`; discard
- `question:parked`: resume; discard (answered + ticket.closed)
- `question:stopped`: retry; back-to-brief (N, endsRun) -> answered + `brief.changes-requested`; discard
- `question:reporter-silent`: close -> answered + `intake.closed{not-planned}`; ask-again -> answered; accept -> answered + `intake.accepted`
- `question:disputed`: not-a-bug -> answered + `intake.closed{not-a-bug}`; accept -> answered + `intake.accepted`; ask-again
- `question:verify-rounds`: one-more-round; accept-anyway -> answered + `verify.overridden{patchId,headSha}`; drop-criteria (keepsNote) -> answered + criteria.dropped; discard
- `question:already-done`: close-as-done -> answered + `ticket.done-elsewhere`; re-run-build -> answered
- `question:deploy-stalled`: check-again -> answered; continue -> answered + `ship.deployed`
- `question:agent`: back-to-brief (N,endsRun, answered+changes-requested), own-answer (N: answered + owner.note), drop-criteria (answered + criteria.dropped + owner.note), accept-anyway (answered + verify.overridden), plus any option of card via agentEntry
- `working` (no card, `canGoBack`): back-to-brief (N, endsRun, only `brief.changes-requested`, no answered)

`archive/discard`: plan `ticket.closed {reason: archived|discarded, note?}` allowed iff `canArchive(state)` (checked outside the lock, refusal `InvalidDecision`, then re-checked inside lock and silently skipped); then `advance`, then effects `notPlanned(verb,person,note)` = question `"<Archived|Discarded> by <person.name ?? 'the owner'>[: note]."` + close `not_planned`. `restore`: allowed iff `closed in archived|closed-on-forge`; if `closed-on-forge` and `closedByAdoptedPull` -> InvalidDecision; effect `reopen` runs BEFORE `ticket.restored` is appended (actor owner), then advance.
`stopRun`: tx: auth, `releaseLive` (none -> `NothingToStop`), append `run.released` per run (owner), then fold and append `question.asked {reason:'stopped', options: canGoBack ? ['retry','back-to-brief','discard'] : ['retry','discard'], text:'You stopped the run.'}` actor owner; advance. `restartRun`: release + advance only.
`askOwner` suggestion rules (`SuggestionRefused`): `criteria` only with `drop-criteria`; `back-to-brief` needs `canGoBack`; other choices need `stage==='verify' && patch!==null`; `drop-criteria` ids validated via `droppedOf`. `parkOnNeed`: question reason `parked` options `['resume','discard']` text=need.

### 3.8 Brief answers (`answers.ts`)
`OWN_ANSWER_MAX=300`, own-answer option id `own-answer`. Open decisions = `record.decisions` with `answer===undefined`. Reject ids not open; each open decision needs exactly one of option (must be in `decision.options[].id`) or own text (trimmed, 1..300); both -> error. `storeAnswers`: sets `answer`, optional `text`, `by:'owner'`, `at:now ISO` and patches `decisions` with `writes:['decisions']`, `by {stage:'brief', runId:'owner'}`.

### 3.9 Verify/review gate (`gate.ts`) and facts
Refusal text format `Gate <rule>: <message>`, path per rule. Verify result rules in order: `author` (build run `leased_by` == verify run lease holder), `stale-patch` (patchId and headSha must equal folded `patch`), `head-moved` (`facts.headCommit === result.headSha`), `checks` (checks not passed/none: criteria claimed met|partial whose verify kind is `test`|`command` refused; `CHECKS_FIX='wait for green checks, or mark it open'`), `proof` (claimed criterion needs non-empty proof ids all in this record's proofs), `failed-proof` (proof with exit_code non-null and != 0), `criterion` (unknown ids), `evidence` (finding with empty `evidence.pointer`), `unproven` (verdict `changes` needs a live finding or a missing/partial criterion; `UNPROVEN_FIX='attach proof or name a finding'`), `verdict` (verdict `pass` while any criterion open|partial|missing, or live findings, refused), `pairs` (visible && pass: every mockup screen needs before+after at width 1280 (REQUIRED_WIDTH) and any other width seen; `after.sha === headSha`). Review rules: `author, stale-patch, head-moved, evidence`. Live finding = status open|fixing and `followUp!==true` (union of record.findings and result.findings by id, result wins).
Result schemas: `reviewResult {headSha,patchId,findings<=20}`; `verifyResult {headSha,patchId,criteria<=7 [{id /^c[1-9][0-9]*$/, status open|met|partial|missing, proof[]}], findings<=20, verdict pass|changes, changes, walkthrough, notVerified, outline<=OUTLINE_MAX nullable default null}` (field schemas from `record/schema`).
Facts SQL: build claimer = `stage_runs.leased_by` of latest `stage='build' AND status='submitted'`; PR = `mirror_items` (workspace, repo, number, kind 'pr', `gone_at IS NULL`) -> `head_sha`; checks = `mirror_checks (item_id, sha)` -> `checksState(checks, requiredCheckNames)`: `none` if no required names, `'pending'` if no PR/head; proofs = `proofs.id, exit_code`; screens = `loadMockups` when `record.visible`; shots = attachments kind before|after with content.

### 3.10 Auto-accept (`auto-accept.ts`, `result-gate.ts`)
`gateResult`: unfinished parts -> `{parts, "Waiting for parts #1, #2"}`; else `autoAcceptFor`: product `auto_accept===true` required; facts; early blockers in order: outsider (`source.external || source.alert`), `door!=='two-way'`, `requiredChecks===0`, criteria total 0 or met<total or `state.overridden`, `dropped>0`, `checks!=='passed'`, open pictures>0, forge issue label `bauherr:needs-owner` (`mirror_items.labels ? label`). Then history: `doneTickets(workspace, product, now, days=30)`; `done===0` blocks; `sentBack*100 > maxSendBack*done` blocks (max default 10, product `auto_accept_max_send_back`). On pass: event `result.accepted {auto:{door:'two-way',criteriaMet,criteriaTotal,checks:'passed',sendBackPercent,maxSendBackPercent}}` actor `factory`, actorId `auto-accept`; engine repeats.

### 3.11 Effects and deferral (`effects.ts`, `deferred.ts`)
Effect kinds: `question{body}`, `close{reason}`, `reopen`, `status`, `review{pr,body}`. Mapped to writer: postQuestion, closeIssue, reopenIssue, status (= fold, `renderStatus`, `setStageLabel(stage)` then `upsertStatusComment(body)`), reviewPullRequest. Target `{recordId, itemId}` from `mirror_items` (kind `pr` for review else `issue`); missing item -> effect skipped silently. If `holdOfRecord` -> `deferUntilHeldEnds` (event `forge.write.deferred {...deferral, held:true}` unless the latest deferred of that kind group is not yet followed by a `forge.write.done` of that kind; close/reopen are one group). On throw: `holdForRecordError` -> defer; error instance of `ProductObserving | TargetNotFound | WrongItemKind` -> `recordRefusal`: for ProductObserving and kind not `status`/`reopen` -> `forge.write.deferred` (draft, no `held`), else `forge.write.failed {kind,target,reason: message||name}`. Other errors swallowed (writer itself records failure). `runEffects` is a no-op without writer.
`sendDeferred(product)`: pending = deferred events with no later `forge.write.done` of same kind and not superseded by a later close/reopen deferral; `close` only sent if `config.autoClose`; then advance live records (`waiting_on<>'nobody' OR parked IS NOT NULL`); then status effect for every record whose fold has `brief==='approved'`. `sendHeld`: same pending set for active products where `data.held=='true'` and no `ticket_sources`->`connections.forge_limits.pausedUntil` in the future.

### 3.12 Attachments / pairs
Limits: `IMAGE_MAX_BYTES=2 MiB`, `HTML_MAX_BYTES=1 MiB`, `RUN_IMAGE_MAX=12`, `RECORD_IMAGE_MAX=30`, `UPLOAD_TTL_MS=10 min`; types png/jpeg/webp (magic bytes) and `text/html` (starts `<!doctype html` or `<html`, valid UTF-8). Kinds `mockup, screenshot, before, after`. `MOCKUP_POLICY` CSP: `sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:`.
Flow: `requestUpload` (checks counts incl. unexpired pending, deletes expired empty rows of run, mints 32-byte hex token, stores sha256(token) and sha256(lease token), expires now+10min) -> `receiveUpload(token,bytes)`: sniff type (415), html size (413), `pendingOf` (token format `/^[0-9a-f]{64}$/` else 404; unknown 404; used 409; expired 410; run must be `claimed` and lease hash equal, else 409), then in record lock re-check, type must equal announced (415), count limits (409), write base64 content, sha256, byte_size; kind `screenshot` also inserts `proofs` row (kind screenshot, source session, sha=`proof_sha`, criterion) and returns `proofId`. `checkUpload` = pre-flight (no lock). `UploadRefused(message,status)`.
Pairs: `screenOf(caption)` = text before first ` (`; `pairsOf(screens,shots)`: widths = {1280} ∪ widths seen for that screen; latest shot per kind per width; `pairProblems(pairs, headSha)` messages per missing before/after/stale after.

### 3.13 Cost
Constants: `MEASURE_DELAY_MS=5 min`, `REMEASURE_MS=60 min`, `MEASURE_WINDOW_MS=24 h`, `BACKFILL_DAYS=90`, `OUTSIDE_RECENT_DAYS=2`, runner lease pattern `leased_by LIKE 'runner-%'`. Gateway user = `workspace-<slug>`. `splitModel`: `^ws-[^/]+/([^/]+)/(.+)$` -> connection=$1, model=$2; `^sub/(.+)$` -> model; null/'' -> `unknown`. Attribution: request with `run` id -> that run (runner); else session requests -> runs of that session where `claimedAt <= at < endedAt`; split evenly (`1/holders`); unpriced (cost null and not failed) makes the cost null (never zero); tokens always counted. `write`: updates `stage_runs.cost_measured_at, cost_usd (coalesce), cost_source 'gateway', input_tokens, output_tokens`, replaces `run_model_cost` rows (day = finished_at date). Outside cost: per-day sums of priced session requests that fall in no run, stored in `instance_state` key `cost-outside:<workspace>` `{days:{YYYY-MM-DD:number}, measuredAt}`; recompute only if last measure older than 60 min; window 2 days if previous else 90.

### 3.14 Webhook intake (`hooks/*`)
`receiveDelivery`: load connection `kind, webhook_secret` (decrypt); no secret or bad signature -> `401`; `markDelivered` (`connections.webhook_delivered_at`); reduce payload to `{items:[{repo,kind,number}], heads:[{repo,sha}]}`; map repo -> `ticket_sources` (case-insensitive, workspace not archived, lowest id); heads -> open mirrored PRs with `head_sha` plus PRs awaiting deploy; queue one `mirror-item` job `{source,kind,number}` each (queue name `poll`, concurrency key `mirror-item:<source>:<kind>:<number>` with `supersedes:true` = dedupe/latest wins); return `202`. Route enforces `MAX_BODY_BYTES = 5 MiB` (413). GitHub: HMAC-SHA256 hex of raw body, header `x-hub-signature-256` = `sha256=<hex>`, constant-time. GitLab: header `x-gitlab-token` constant-time compare via sha256 digests. Event maps: GitHub `issues`, `issue_comment` (issue or PR if `issue.pull_request` present), `pull_request`, `pull_request_review`, `check_run`/`check_suite` (their `pull_requests[]`), `deployment_status` (`deployment.sha` head), `status` (`sha` head). GitLab `Issue Hook`, `Merge Request Hook` (`object_attributes.iid`), `Note Hook` (noteable_type Issue|MergeRequest), `Pipeline Hook` (MR iid else head `object_attributes.sha`), `Deployment Hook` (`commit_url` `/commit/<7..64 hex>`). Anything else / bad shape -> nothing (still 202).

### 3.15 Steering (`steer/*`)
`steerTurn`: view = `ticket(payload,{workspace,recordId})`; steering conversation titled `Ticket <recordId> steering` (find or create, bound to record); history last `6` messages + new user text; merged consecutive same-role turns, starting at first user turn; LLM call `model(workspace, systemOf(view), turns)`; on throw: store user text + assistant `FALLBACK_NOTE='The factory could not answer; post this as a comment?'`, return `{kind:'comment', body:text}`. Else `parseReply` (first `{` to last `}` JSON, else plain text as `say`; `say<=1500`, `tool` default `answer`, `note<=NOTE_MAX`, `criteria[]`) and `intentOf`: tool `answer` -> text (or `I have nothing to add.`); `comment_to_agent` needs `note` else refused; other tools = a decision option: must be in `view.decision.options`, `needsNote` entries need note, `drop-criteria` validated by `droppedOf`; for `brief`+`approve` answers filled with each open decision's `recommended`. Intent texts: `You asked me to <WORDS[choice]> on #N.` Both messages stored in one tx. Nothing is ever written to the ticket by steering itself; the caller executes `decide`/comment from the returned outcome. `UNDONE_NOTE = '*Undone. Nothing was written.*'`. Context sent to LLM: ticket facts JSON (texts cut at 200 chars + `...`, last 5 open findings, last 5 owner events) plus fixed SYSTEM prompt (verbatim in `steer/context.ts`; treat as prompt asset to copy exactly).

### 3.16 Conversations
Limits: `FILE_MAX_BYTES=10 MiB`, `MESSAGE_FILES_MAX=10`, `MESSAGE_TEXT_MAX=10_000`, text types `text/plain, text/markdown, text/csv`; file types = png, jpeg, webp, pdf + text. `checkedFile(declared,bytes)`: empty -> 400; >10 MiB -> 413; declared type (before `;`) must match content sniff: image by magic, pdf by `%PDF-`, text = no NUL and valid UTF-8; else 415. `appendMessage`: text > 10000 -> 413, files > 10 -> 413, empty text and no files -> 400, insert, then attach files: UPDATE files in same conversation with `message_id IS NULL`; count mismatch -> 409 `An attached file is unknown or already sent.` Content stored base64 in `conversation_files.content`. `listMessages` returns messages + attached files; `commentFilesOf/commentFileOf(recordId)` read via conversations bound to a record.

### 3.17 Alerts
Route: unknown/invalid product, setting off, no secret, or wrong `Authorization: Bearer <secret>` -> 404 (indistinguishable). Body cap `MAX_ALERT_BYTES=256 KiB` (413, enforced while streaming). Rate limit per product in-memory fixed window `ALERTS_PER_MINUTE=30`, window 60s, charged per alert (count = alerts.length or 1) -> 429 `retry-after: 60`; check happens before 413/400. Parse: Grafana/Alertmanager `{alerts:[{status,labels,annotations,fingerprint,generatorURL|panelURL}]}` (max 20 used) or generic `{title,fingerprint,description?,severity?,url?,status?}`; title = `annotations.summary ?? labels.alertname ?? 'Production alert'` <=200, description <=2000, severity words critical|page|fatal -> critical, high|error -> high, else normal; fingerprint = given or JSON of sorted label entries; url only http(s); resolved = `status==='resolved'`. Else 400 `Send Grafana or Alertmanager JSON, or {title, fingerprint}.`
`receiveAlert` (tx + `pg_advisory_xact_lock(hashtext('alert'), hashtext('<product>:<sha256(fingerprint)>'))`): open ticket for hash (records where `data.source.alert = hash` and last of `TERMINAL_EVENTS|ticket.restored` is not terminal) -> comment on forge issue (`commented`); else resolved -> `ignored`; else if >= `NEW_TICKETS_PER_HOUR=20` new alert tickets (non-storm) in the last hour -> replace by storm alert (fingerprint `alert-storm`, title `More than 20 new alerts in an hour`, severity high) and recurse; else open forge issue (title `Production alert: <inert title>` <=120, body framed as untrusted data, reference `bauherr-alert-<product>-<hash16>-<earlierCount>`), create record `{type:'bug', source{forge,repo,number,reporter:'production alert',external:true,backlog:false,alert:hash}}`, `setRank(critical -2, high -1, normal 0)` (`opened`). Response `202 {opened,commented,ignored}`; forge `WriteError` -> 502 `{error}`.
TERMINAL_EVENTS (views/sql.ts): `result.accepted, production.approved, ticket.closed, ticket.done-elsewhere, intake.closed, brief.discarded`.

### 3.18 Memory documents
Scopes `factory | workspace | product`; stages `brief, build, review, verify`; labels `Brief, Build, Review, Verify`; `runStageOf(stage,role)`: verify+reviewer -> `review`; brief|build|verify -> same; else null. Document = append-only `memory_document_versions`; latest `id` wins; `DOCUMENT_MAX_LINES=200`, reasons `edited | retro`. `saveDocument` permission: factory scope needs `person.role==='admin'`; workspace/product need `mayDecide`; product must belong to workspace (`MemoryNotFound` otherwise). Section parse: `## <heading>` lines with heading in `All stages, Brief, Build, Review, Verify` (case-sensitive); `partsFor(body,stage)` = `All stages` + `<stage label>` joined `\n\n`. `selectDocumentParts` returns non-empty parts for factory, workspace, product in that order.

### 3.19 lean.ts
`MODULES = {intake, brief, build, review, verify}`; `skillFor(stage,role)` reads `<PACK_DIR>/skills/<moduleKey>.md` (null if no module/file); `tierFor(role)` parses `<PACK_DIR>/pack.yaml` via `tierIn`, else `DEFAULT_TIER`; `retroSkill`, `requestSkill` read `skills/retro.md`, `skills/request.md` (throw if missing).

## 4. Persisted data (tables, as used here; column names snake_case; every table also has `workspace_id`, `created_at`, `updated_at` unless noted)

| Table | Fields touched | Meaning |
|---|---|---|
| `records` | id, workspace_id, product_id, source_forge, source_repo, source_number (unique with workspace), stage text, waiting_on text, rank int default 0, version int default 1 (optimistic lock for `patchRecord`), card jsonb `{card:'question'\|'brief'\|'result',reason,options[],text?,suggestion?,seq}`, status_comment_id, status_comment_hash, parked text (human reason why nothing runs), pr int (set by appendEvent on `build.submitted`/`pull.adopted`), data jsonb (`TicketRecord`: source{forge,repo,number,reporter,external,backlog,adopted?,readiness?,alert?}, type, goal, criteria[{id,text,status,verify{kind},...}], dropped[], decisions[{id,options[{id}],answer?,text?,by?,at?,recommended}], findings[], risk{door,areas}, visible, relations[], ...) | projection + record body. Row lock `SELECT ... FOR UPDATE` is the serialization point |
| `events` | id (monotonic order), record_id, type, actor, actor_id, data jsonb | append-only log; `findLast` / `id >` comparisons rely on id order |
| `stage_runs` | id, record_id, stage, role, status, fingerprint, attempt, lease_token_hash, leased_by, lease_expires_at, steps jsonb, result jsonb, error, cost_usd numeric, input_tokens, output_tokens, cost_source, cost_measured_at, client_session, context, model, criteria_checks, started_at, finished_at | runs; partial unique index on `record_id` where status in (queued, claimed) |
| `run_model_cost` | run_id, model, connection, day text, requests, failed, cost numeric, input_tokens, output_tokens | per-model cost split |
| `proofs` | record_id, criterion, kind, source, sha, body, url, exit_code, attachment_id | evidence referenced by verify results |
| `attachments` | record_id, run_id, stage, kind, caption, content_type, byte_size, sha256, content (base64, hidden), token_hash unique, lease_hash, expires_at, criterion, proof_sha, screen, width | uploads (content NULL = pending) |
| `memory_document_versions` | product_id?, workspace_id?, scope, body, author, reason | versioned docs |
| `conversations` | title, record_id? | chat threads (steering title `Ticket <id> steering`) |
| `conversation_messages` | conversation_id, role (user\|assistant), text | |
| `conversation_files` | conversation_id, message_id?, name, content_type, byte_size, content (base64) | |
| `request_drafts`, `retros`, `retro_messages` | defined in collections.ts; used by requests/retro areas | out of kernel logic |
| `instance_state` | key (unique), value jsonb, updated_at | `cost-outside:<workspace>` |
| read-only here | `products` (staging_url, deploy_checks, deploy_wait_minutes, risk_areas, required_checks, auto_close, auto_accept, auto_accept_max_send_back, state, incident_intake, incident_secret (encrypted), workspace_id), `workspaces` (slug, archived_at), `connections` (kind, webhook_secret encrypted, webhook_delivered_at, forge_limits.pausedUntil), `ticket_sources` (connection_id, product_id, repo), `mirror_items` (workspace_id, source_id, repo, number, kind issue\|pr, state, head_sha, gone_at, labels jsonb), `mirror_checks` (item_id, sha, name, status, conclusion), `agent_sessions` (workspace_id, client_session) | |
| `mirrorCollections` | spread into collections.ts | mirror area owns |

Access in Payload: read = `isBauherr(user)`; create/update/delete = closed (all writes are raw SQL from the kernel). The Rust port replaces this with API-level authz.

## 5. Config

| Source | Key | Default / use |
|---|---|---|
| env | `BAUHERR_PACK_DIR` | `<cwd>/../../pack`; skills + `pack.yaml` |
| Config (per record, from product via `lifecycleConfig`) | caps | `{verifyRounds:3,reporterRounds:2,failedRuns:2}` |
| | riskAreas | `products.risk_areas ?? []` |
| | deployNames | `namesOf(deploy_checks)` + (`staging_url` non-blank ? `['Staging deployment','Staging version']`) ; `deployChecks = deployNames.length>0` |
| | deployWaitMinutes | `products.deploy_wait_minutes ?? 60` |
| | requiredCheckNames / requiredChecks | `namesOf(required_checks)` (comma list, trim, dedupe); requiredChecks = non-empty |
| | autoClose | `auto_close !== false` |
| Constants | see 3.x: NOTE_MAX 1000, OWN_ANSWER_MAX 300, MAX_ADVANCE_STEPS 10, LEASE_MS 30 min, DEPLOY default limit 60 min, upload/alert/cost constants |
| secrets | `lib/secrets decrypt` for connections.webhook_secret and products.incident_secret | cipher from other area |
| Payload jobs | schedule `0 * * * * *` for expire-runs and sync-mirror; queue `poll` for mirror-item | port: tokio interval tasks + dedup queue |

## 6. Coupling to replace

| Coupling | Where | Port note |
|---|---|---|
| Payload `payload.db.drizzle.execute(sql...)` raw SQL everywhere; `Conn` wrapper | all stores | sqlx `PgConnection`/`Transaction`; `Conn` becomes `&mut PgConnection` |
| `drizzle.transaction` + `FOR UPDATE` | conn.ts, alerts, steer/turn | sqlx tx; `inLockedProduct` used only by `releases/run-store.ts` |
| Payload `TaskConfig` (schedule, retries 0, concurrency key, supersedes) | expire-task.ts, jobs.ts, hooks/queue.ts (`payload.jobs.queue`) | own scheduler; per-key dedupe |
| Next route handlers using `Request`/`Response`, `Headers`, `Buffer`, `TextDecoder`, `node:crypto` | alerts/route, attachments/body, hooks/receive | axum extractors; `hmac`, `sha2`, `subtle` ct-eq |
| `zod` as the schema+validation layer (events, results, steering reply, alerts, rows) | all | serde + explicit validation fns; exact bounds above |
| `bun` runtime fs (`readFile`), `yaml` | lean.ts | std::fs, serde_yaml |
| Collections in `collections.ts` incl. `mirrorCollections` | | hand-written migrations |
| Other areas called: `record/store` (appendEvent, readEvents, patchRecord, setProjection/Card/Parked/Rank, createRecord), `run/leases` (enqueue, claim, authorize, release, releaseLive, expire, hashOf), `run/store` (finishRun, markRefused, readRun), `forge/*` (ForgeWriter, errors ProductObserving/TargetNotFound/WrongItemKind, `holdOfRecord`, `holdForRecordError`, `isFixableRefusal`, `MergePending`, `BranchUpdate`, `stackBaseOf`, `stackedOnRecord`, `renderStatus`), `relations/*` (blockersOf, blockedByRecord, waitingEpicsOf, unfinishedParts, createKept), `intake/pacing` (pacing, resumeParked), `record/schema` (TicketRecord etc.), `record/drop` (dropCriteria), `mirror/*` (checksState, pullsAwaitingDeploy, react), `views/*` (ticket, attachments loadMockups, time-load doneTickets, failures, ticket-parts closedByAdoptedPull), `requests/*` (markdown inert, send sourceOf), `retro/model` (LLM), `lib/people` (isBauherr), `lib/secrets`, `refine/*` (refSchema, markSchema), `modules/*` |
| Callers into this area | `app/(app)/**/actions.ts`, `app/api/**/route.ts`, `jobs/*` (engine-deps, runner, intake, measure-cost, index), `run/mcp/*`, tests | |

Circularity: `decide.ts` <-> `engine.ts` <-> `effects.ts` <-> `deferred.ts`; `ask.ts` imports `decide.droppedOf`; `submit.ts` imports `ask.parkOnNeed`; `memory-documents` imports `decide.mayDecide`. Keep pure parts (events/state/fold/lifecycle/decisions/gate) in a dependency-free crate/module.

## 7. Reduce candidates

| Item | Evidence | Confidence |
|---|---|---|
| `QUESTION_REASONS`, `QuestionReason` (decisions.ts) | grep: no use outside decisions.ts | high |
| `isEarlyBlocked` export | no importer outside auto-accept.ts | high |
| Duplicate stream-with-cap readers `attachments/body.ts readCapped` vs `alerts/route.ts readText` | same loop twice; axum `DefaultBodyLimit`/`Limited` replaces both | high |
| Duplicate constant-time compare: `hooks/verify.ts`, `alerts/route.bearerFits`, `attachments/store.sameHash` | three implementations | high |
| `expire-task.ts`, `jobs.ts` Payload task wrappers | pure adapters over `expireRuns` / mirror sync | high (replace by scheduler) |
| `production.approved`, `production.held`, `RETIRED_QUESTIONS=['production']`, `isRetired` in fold; production events in `views/sql`, timeline, labels, request-list | migration `20261125_120000_drop_production_gate` + test `drop-production-gate`; replay test "same state as without them" | medium: drop from event enum and strip at import; check import of old histories whose `production.approved` was the only terminal marker (views treat it as done; fold ignores it) |
| `ACTORS` includes `reporter`; used only by record/store validation | no producer in kernel (reporter events use actor?) check | low |
| `RETRY_BRIEF` named const only used in decisions.ts | | low |
| Deferred-pending logic exists twice: JS `alreadyDeferred` (effects.ts) and SQL `pendingOf` (deferred.ts) | same "latest of kind group without later done" rule | medium |
| `statusOf` re-reads events and re-folds although caller has state | effects.ts 62-77 | medium |
| `memory.ts Who.workspace` | `allowed()` uses `target.workspace`, never `who.workspace` | medium |
| `Config.deployNames`, `deployWaitMinutes` not used by kernel (used by mirror/react) | | low (keep, other area) |
| `conversations/store`: `readFile` vs `commentFileOf` near duplicates; `conversationRecord`/`conversationWorkspace` only for access checks | | medium |
| `steer/store.findSteerConversation` title-based lookup (`Ticket N steering`) | could be an explicit column/kind on `conversations` | medium (design) |
| `lifecycle.ts` re-exports `fold`, `State`; `fold.ts` re-exports state types | import indirection | high (collapse) |
| `instruction-files.ts` | view helper living in core root, used by views + memory page only | medium (move to views area) |
| `decisions.ts` `droppedByAgentAsk` vs verify-rounds `dropping(...)` + `acceptAnyway` twice | table could be data | low |
| `auto-accept.ts DEFAULT_MAX_SEND_BACK`, `SEND_BACK_DAYS` | only local; fine | low |
| `request.commented`/`run.comments.delivered`/`brief.refined`/`brief.refine-failed` listed in fold QUIET | owned by requests/refine areas | n/a |
| `ModuleKey 'review'` mapping | could key by (stage,role) directly | low |

## 8. Tests pinning behaviour (apps/server/tests; bun:test, need Postgres via `core/db.ts`)

Pure: `core/fold.test.ts`, `core/events.test.ts` (sample per event type, 2 and 4 options ok, unknown type rejected), `core/gate.test.ts` (briefGate order + `fingerprint`), `core/next.test.ts`, `next-owner`, `next-review`, `next-deploy`, `core/replay.test.ts` (happy-path step table; fold/next deterministic and total over 400 random event sequences; Lcg seed 20261119), `core/decide.test.ts` (decision table has exactly the specified rows; note/patch carrying), `core/cost.test.ts`, `core/auto-accept-rules.test.ts`, `core/deploy.test.ts`, `core/hooks-reduce.test.ts`, `core/hooks-verify.test.ts`, `core/verify-gate.test.ts`, `core/chunks.test.ts`.
DB flows: `engine.test.ts`, `effects.test.ts`, `deferred-flow`, `deferred-replay`, `forge-held-effects`, `forge-hold-tasks`, `concurrency.test.ts`, `stop-run.test.ts`, `expire-task.test.ts`, `archive-flow`, `back-to-brief(-flow)`, `drop-criteria`, `drop-production-gate`, `already-done-flow`, `adopted-flow`, `adopted-path`, `accepted-done`, `blocked-flow`, `conflict-flow`, `stacked-ship-flow`, `merge-refusals`, `merge-transient`, `merge-wiring`, `deploy-flow`, `auto-accept-flow`, `verify-gate-flow`, `fewer-rounds`, `open-feedback-flow`, `parked-need`, `readiness-*`, `reporter-due/remind`, `lifecycle-config`, `modules(-flow)`, `attach-tool`, `alerts.test.ts`, `hooks-route.test.ts`, `steer.test.ts`, `memory-documents.test.ts`, `cost-measure.test.ts`, `leases.test.ts`, `runner-*`, `../conversations.test.ts`, `../attachments-routes.test.ts`, `../memory-editor.test.ts`. e2e (Playwright, apps/server/e2e): `inbox-steer.spec.ts`, `conversation.spec.ts`, `connection-webhook.spec.ts`, `comment-handover.spec.ts`, `memory-editor.spec.ts`, `factory.spec.ts`.

Checklist the port must keep:
- [ ] Fold: pure, deterministic, total on any event order; ignores `forge.write.*`, quiet events, retired events; `last` set only on non-skipped events.
- [ ] `next` rule order; happy-path step sequence in `replay.test.ts` verbatim.
- [ ] Brief gate priority and the `sent-back` fallback.
- [ ] Decision table rows exactly as listed in 3.7; note requirement per entry; `owner.note` insertion rule.
- [ ] Stale decision refused (ask and seq); exactly one of two concurrent identical decisions succeeds; seq of open card stable across repeated advances; earlier Brief card seq refused when a later one is open.
- [ ] Only Admin/Bauherr of workspace may decide; refusal before any change.
- [ ] Submit: wrong token refused, second submit refused, one fix turn then `run.failed invalid-result`, patch outside `module.writes` refused, concurrent submits: one wins.
- [ ] failRun/releaseRun/expire append the right events and enqueue a new run; expire only past-lease runs.
- [ ] Gate rules and messages (prefix `Gate <rule>:`), pairs rule at width 1280.
- [ ] Effects: question + status-comment edit-in-place + close; refused effects of observing product become drafts (deferred) or `forge.write.failed`; no throw on forge failure; no-op without forge; deferral on hold; replay after unhold/activate sends the others if one fails and retries only that one.
- [ ] Merge: refusal -> `run.failed runId 'merge'` -> question `failed-runs [check-again, discard]`; transient/hold -> parked "Merge will be retried", no failure event; stacked-on-open parks.
- [ ] Auto-accept thresholds exact (`sentBack*100 > max*done` blocks; equal passes).
- [ ] Alerts: 404 uniformity, 413 while streaming, 429 charged per alert, 20 tickets/hour storm cap, dedupe by fingerprint, resolved comments / ignored, rank by severity, untrusted-text framing.
- [ ] Webhooks: 401 on bad/no signature or no secret, 413 over 5 MiB, 202 otherwise, one job per distinct item, status events fan out to open PRs with that head sha.
- [ ] Steer: LLM failure -> comment proposal, nothing written; invalid reply -> plain answer; one conversation per ticket, history of 6; prompt kept small.
- [ ] Conversations/attachments: 10 MiB cap and type sniff, file cannot attach twice, upload address one-time/expiring/lease-bound, 12/30 image limits.
- [ ] Cost attribution: even split, unpriced never zero, runner by run id, outside-run daily sums.

## 9. Gotchas and open questions

1. `advance` is NOT run under the record lock (only decide/submit/archive/stop/ask tx are). Two concurrent advances can both append the same `emit`/`ship.merged`/`ticket.blocked` and both call the forge merge. Only `enqueue` is idempotent (partial unique index). Decide in the port: per-record advisory lock or in-process per-record mutex around `advance`; and make `ship.merged` idempotent (fold is tolerant, forge merge is not).
2. `decide` is not atomic with its follow-ups: tx commits, then `advance`, `createKept`, `runEffects`, `resumeParked` run separately; a crash between loses forge close/review effects (no outbox). Candidate: write effects as `forge.write.deferred`-style outbox rows in the same tx.
3. `archive/restore` ordering: `restore` performs the forge `reopen` BEFORE appending `ticket.restored`; `archive/discard` effects run after events even if the locked re-check skipped the append.
4. `question:parked` `discard` appends `ticket.closed{discarded}` but `parked` is NOT in `DISCARDING`, so no forge close/comment effect is issued (other discard asks do). Likely bug; confirm intended.
5. `passIfSettled` folds without `foldOptions` (only `patch`/`stage` read, harmless) and appends `verify.passed` with fake `runId:'dropped-criteria'`.
6. Card seq = `events.length` (event count, not event id) at raise time; `question.asked` increments seq by 1 after append. Must be reproduced exactly (or replaced by a stored monotonic counter) since UI echoes `seq` back. JSON compare in `raised()` is key-order sensitive; use structural equality.
7. `fold` default `requiredChecks: undefined` == required (checks 'pending'). Callers must pass real options; `foldOptions(config)` copies `deployChecks` too (affects `shipped`).
8. `intake.closed`, `ticket.closed`, `brief.discarded` do not move stage; UI/SQL derive "done" from `TERMINAL_EVENTS` table in `views/sql.ts` (includes retired `production.approved`) while fold ignores it. Keep both derivations consistent in the port (single source).
9. `advance` cascade recursion has no cycle guard (`blockedBy`, `stackedOn`, epics); relies on acyclic relations and on `advanceOne` returning true only for merged/closed records.
10. `run.failed` event is `stage:'ship', runId:'merge'` for merge failures (magic string) and counts toward `failedRuns` and sets `mergeRefused`; `failure` text only kept for brief-stage failures.
11. `Step.card` for `brief`/`result` has `options: []`; options for those asks come from the `DECISIONS` table, not the card. `decision.options` in views derive from DECISIONS keys.
12. Gate uses `stage_runs.leased_by` to prove "non-author"; runner leases are `runner-*`; session ids otherwise. `LIKE 'runner-%'` also drives cost attribution.
13. `parseEvent` is strict at read time: a historical event that fails the schema breaks `readEvents` for that record. The import must normalize/validate old events (and decide about `production.*`, `brief.refine*`, optional `auto`).
14. Alert dedupe relies on `records.data->'source'->>'alert'` JSON path; new schema should make `alert_hash` a column with an index.
15. Rate limiters (`allowAlerts`) are per-process memory; fine for single binary, wrong for multiple instances.
16. Questions for the designer: (a) keep `events`-as-source-of-truth with projection columns on `records` (waiting_on, stage, card, parked, version) or compute projection on read; (b) single process assumed (in-process mutex acceptable)? (c) keep base64 content in Postgres text for attachments/conversation files or use bytea / object store; (d) is `records.version` optimistic locking still wanted next to the row lock; (e) retire `production.*` and `reporter` actor in the new schema; (f) steering prompt SYSTEM text and refine/request skills are product assets: copy verbatim.
