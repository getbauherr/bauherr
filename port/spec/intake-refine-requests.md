# Spec: intake / refine / requests

Source root: `apps/server/src/`. Scope: `core/intake`, `modules/intake`, `core/refine`, `core/requests`. All 38 files read completely.
Event-sourced: `records` row + append-only events (`readEvents`/`appendEvent`, `fold`). Out-of-scope helpers named here (`advance`, `fold`, `createRecord`, `inLockedRecord`, `ForgeWriter`, `RetroModel`, `mirror/search`, `conversations/store`, `record/store`) belong to other specs.

## 1. Purpose and inventory

Purpose: (a) Intake: decide which forge issues/PRs become Bauherr records, ask the reporter for missing info, remind/silence, pace backlog Briefs. (b) Refine: owner chats with LLM over the Brief (decisions, patches, mockup pins). (c) Requests: in-app "new request" chat that drafts a ticket, sends it as forge issue + record, plus owner/PO comments on a request that flow to forge and to the running agent.

| Path | Lines | Role |
|---|---|---|
| core/intake/select.ts | 38 | pure: issue -> enter/hold/skip |
| core/intake/candidates.ts | 168 | SQL load of un-recorded open issues; daily-budget counts; `classify` |
| core/intake/enter.ts | 71 | `enterIssues`: create records (adopted + normal), `advance` |
| core/intake/adopt.ts | 178 | pure PR adoption rules + SQL `loadAdoptions` |
| core/intake/held.ts | 25 | `heldItems` view for the board (held issues + reason) |
| core/intake/pacing.ts | 39 | `pacing` MayStartFn (backlog Brief limit), `resumeParked` |
| core/intake/timing.ts | 71 | reporter remind/silent sweep (`remindReporters`, `reporterDue`) |
| core/intake/posted.ts | 10 | `questionPostedAt(events)` |
| core/intake/questions.ts | 12 | questions comment text format + heading regex |
| core/intake/facts.ts | 81 | pure: missing fields, reporter rounds, `intakeFacts` |
| core/intake/facts-store.ts | 30 | `loadIntakeFacts` (mirror item+comments+similar) |
| core/intake/connected.ts | 8 | `markConnected` (set `products.connected_at` once) |
| modules/intake/module.ts | 74 | intake stage module: result schema + `apply` -> events/effects |
| modules/intake/eval/run.ts | 83 | eval harness (THRESHOLD, settle, evaluate) |
| modules/intake/eval/cases.ts | 174 | 12 eval cases |
| core/refine/context.ts | 91 | system prompt, context JSON, user message text |
| core/refine/output.ts | 66 | LLM output schema + tolerant JSON extraction |
| core/refine/patch.ts | 177 | Brief patch schema + `applyBriefPatch` + marks |
| core/refine/refs.ts | 41 | ref grammar, labels, part mapping |
| core/refine/turn.ts | 143 | `refineTurn`: one LLM turn, persist in locked tx |
| core/refine/answer.ts | 109 | owner inputs -> `RefineFrom` (answer/own/pin/retry) |
| core/refine/view.ts | 106 | `refinementOf(events)` projection for UI |
| core/refine/mockup.ts | 53 | latest HTML mockup attachment / new version |
| core/refine/mirror.ts | 9 | after refine: re-post status comment effect |
| core/requests/fields.ts | 45 | per-type required fields, limits, `readiness` |
| core/requests/questions.ts | 55 | question schema, round rules, problem-first |
| core/requests/reply.ts | 49 | model reply schema, parse, context JSON |
| core/requests/turn.ts | 125 | `takeTurn`: chat turn on draft |
| core/requests/store.ts | 119 | `request_drafts` CRUD, draft files |
| core/requests/view.ts | 45 | `draftView` for UI |
| core/requests/actions.ts | 55 | join / close / choose type |
| core/requests/send.ts | 104 | `sendRequest`: issue + record, idempotent |
| core/requests/similar.ts | 45 | word-overlap duplicate offer |
| core/requests/comments.ts | 128 | comment conversation, `postComment`, `commentsOf` |
| core/requests/issue-comment.ts | 86 | comment -> forge comment text + send |
| core/requests/handover.ts | 39 | unseen comments -> agent run (delivery events) |
| core/requests/markdown.ts | 43 | inert text escaping, HMAC file/picture URLs |
| core/requests/errors.ts | 8 | `RequestError`, `RequestInvalid`, `QuestionsRefused` |

## 2. Public surface

### 2.1 intake
| Symbol | Behaviour | DB / network |
|---|---|---|
| `select(item, settings, facts) -> {action: enter|hold|skip, reason}` | Order of SKIPS: `not-an-issue`(kind!=issue), `closed`(state!=open), `gone`, `bot`(authorIsBot), `assigned`(assignees>0), `excluded-label`(any label in settings.excludedLabels) -> skip. Then `authorTrusted` -> enter `trusted-author`. Else no label `bauherr:intake` -> hold `outside-author`. Else admitted today by author >= `outsideIssuesPerDay` -> hold `budget`, else enter `intake-label`. | pure |
| `INTAKE_LABEL = 'bauherr:intake'` | also used by UI IntakeSection | |
| `loadCandidates(product|null, workspace|null)` | open `issue` mirror_items without a `records` row (match workspace, forge kind, repo, number), workspace not archived, ordered `forge_created_at, id`. Attaches `connected_at`, `imported` (ticket_sources.imported_at not null), readiness check key, product settings. | reads mirror_items, workspaces, products, ticket_sources, connections, records, instance_state |
| `admittedToday(now, workspace|null) -> Map<product,{author:count}>` | records created >= now-24h with `data.source.external=true`, grouped by product and `data.source.reporter` | reads records |
| `classify(now, product, workspace=null) -> {candidate, selection}[]` | `asFactoryIssue`: if candidate has readiness check (factory-created ticket), force `authorTrusted=true, authorIsBot=false`. Runs `select` in order; when `enter` and author not trusted, increments in-memory admitted count (so budget is applied within one batch). | |
| `askedByFactory(c)` = `readiness !== null` | | |
| `enterIssues(deps) -> recordIds[]` | 1) `loadAdoptions(null)`: for each with `imported`: tx{`createRecord` type `change`, source adopted; if no events yet append `pull.adopted {pr, headSha, patchId:'adopted:<sha>'}` actor factory}; then `advance(id)`. 2) `classify(now,null)`: for each `enter` and `imported`: tx{`createRecord` type `change`; if askedByFactory and no events -> append `intake.accepted`}; `advance(id)`. Source: `{forge,repo,number,reporter,external:!trusted,backlog, readiness?}`; `backlog = connectedAt!==null && createdAt < connectedAt`. Adopted source: `{..., number: issue, reporter: issueAuthor, adopted:{pr}}`. Items of a source not yet imported are never entered. | writes records, events; calls engine |
| `adoption(pull, linked, excludedLabels)` | pure; SKIPS in order: `closed`(state!=open), `draft`, `gone`, `no-head-commit`(headSha ''), `bot`, `outside-author`(!authorTrusted), `opened-after-connect`(connectedAt null OR createdAt >= connectedAt). Then open = linked with state open and not gone: none -> `no-open-issue`; >1 -> `several-issues`; issue label in excluded -> `excluded-label`; `hasRecord` -> `has-record`; else adopt issue.number | |
| `loadAdoptions(product|null) -> AdoptionCandidate[]` | SQL: open non-gone PRs with `closes` jsonb array length>0 (ORDER BY forge_created_at,id), joins linked issues from `closes`; dedupe by `workspace/repo#issue` (oldest PR wins, `taken` set) | reads mirror_items.closes, records |
| `heldItems(product, now) -> HeldItem[]` | classify filtered to `hold`: `{itemId,repo,number,title,url,author,reason}` | used by board (StageColumn, HeldCard, lane-count) |
| `pacing(payload): MayStartFn` | for stage `brief` of a record with `source.backlog=true`: counts other records of same product with stage brief+backlog and (card=brief OR a stage_run brief in queued/claimed); if count >= limit -> `{ok:false, reason:"<n> Brief cards of backlog tickets wait on the owner (limit <L>)"}`. limit = `products.backlog_brief_limit ?? 5`. Non-brief / non-backlog -> ok. | reads records, products, stage_runs |
| `resumeParked(deps, near|null)` | per product (DISTINCT ON product, ORDER BY rank,id) the first record with `parked IS NOT NULL` (all products if near null, else product of record `near`) -> `advance(id)` | |
| `reporterDue(state, postedAt, now, timing) -> 'remind'|'silent'|null` | null unless `state.reporter.waiting` and postedAt set. days=(now-postedAt)/86_400_000. `>= silentDays` -> silent; else `>= remindDays && !state.reporter.reminded` -> remind | pure |
| `remindReporters(deps, writer)` | for each record with `waiting_on='reporter'` (timing from product `reporter_remind_days ?? 7`, `reporter_silent_days ?? 21`): in locked tx re-fold, recompute due, append `reporter.reminded` or `reporter.silent` (actor factory). After tx: remind -> find mirror issue item, `writer.postQuestion({recordId,itemId}, REMINDER)` errors swallowed; silent -> `advance(id)` | |
| `REMINDER` | `'We are still waiting for your answer to the questions above. Reply here when you can; the ticket stays open until then.'` | |
| `questionPostedAt(events)` | last `intake.asked` index; first later `forge.write.done` with `data.kind==='question'` -> its createdAt, else null | used by views/ticket.ts, mirror/react-store.ts |
| `questionsBody(round, qs)` | `"Questions, round N"` + `"i. text\n   Suggested: s"` per question + `'Answer "yes" to accept every suggestion, or reply with a number and your answer.'` joined by blank lines | used by module + tests |
| `QUESTIONS_HEADING = /^Questions, round (\d+)/` | | |
| `REQUIRED_FIELDS` | bug: `what happened, what was expected, steps to reproduce, where`; change: `who needs it, what, why`; question: [], chore: [] | UI IntakeView |
| `sectionsOf(body)`, `missingFields(type, body)` | Markdown parse (below). missing = required fields with no section whose lower-cased name `includes(field)` and non-empty and not `_?no response_?` | pure |
| `roundsOf(reporter, comments)` | factory comments = body starts with `DISCLOSURE` and remainder matches QUESTIONS_HEADING; per round: replies = comments by `reporter`, non-factory, strictly after the question and strictly before next question; `round` = number in heading else index+1 | pure |
| `intakeFacts(input)` -> `{missing, similar (first 5), rounds}`; `SIMILAR_LIMIT=5` | | |
| `loadIntakeFacts(payload, stored)` | finds mirror issue by workspace/repo/number; comments from `mirror_comments`; `similarItems(item.id, 5)` | used by views/ticket.ts (stage intake) and run/pack.ts (stage intake) |
| `markConnected(product, now)` | `UPDATE products SET connected_at=now, updated_at=now() WHERE id AND connected_at IS NULL` | called by product-handlers.ts on first repo connect |
| `intake` module (`defineModule`) | stage `intake`, role `builder`, writes `['type']`. See state machine 3.1 | |

### 2.2 refine
| Symbol | Behaviour |
|---|---|
| `refineTurn(payload, deps{model, writesMockups(ws)}, {workspace, recordId, from}) -> {kind:'refined',status,note}|{kind:'failed',reason}` | `prepare`: read record, latest HTML mockup, `canMockup = mockup!==null && writesMockups(ws)`, turns from `refinementOf(events)`, system prompt. Model call `model(ws, system, [{role:user, content: messageOf(from)}])` + `parseRefine`. Any error there -> append `brief.refine-failed {from, reason (<=300 chars, '' -> 'unknown error'), unreachable? (ModelNotConnected)}` actor factory, return failed. Then `persist` in `inLockedRecord`: version check (`VersionConflict` if record version differs from prepared), `applyBriefPatch` (mockup removed from patch when !canMockup), `settle` decisions, optional new mockup attachment, `patchRecord` (writes = changed fields, by `{stage:'brief', runId:'owner'}`), append `brief.refined`. `PatchRefused/InvalidPatch/VersionConflict` in persist -> failed event (no changes persisted); other errors rethrown. |
| `answerDecision(person, input, now) -> RefineFrom` | locked tx: `assertBriefOpen` (mayDecide(person, workspace) else `NotAllowedToDecide`; `card.card==='brief'` else `InvalidDecision`), decision must exist and be unanswered, option must belong to decision; `storeAnswers(tx, id, stored, {options|own}, now)`; returns `{kind: own?'own':'answer', text (own text or option label), decisionId, ref?: input.ref ?? decision.part}` |
| `answerInput` zod | recordId int>0, decisionId, exactly one of `option` / `own` (trim 1..`OWN_ANSWER_MAX`), optional ref |
| `pinFrom(person, input)`/`pinInput` | checks brief open, attachment must equal latest HTML mockup id (else "newer version" error); `n = max(pin n over refinementOf(events).pins, 0)+1`; returns `{kind:'pin', text, pin:{n,attachment,x,y}}`; x,y 0..100 |
| `retryFrom(person, recordId, failedId)` | returns `from` of the failed entry (match `event id`), else `InvalidDecision('That refinement already went through...')` |
| `mirrorRefined(deps, recordId)` | if `fold(events).returned` is true -> `runEffects(deps, id, [{kind:'status'}])` (re-post status comment) |
| `refinementOf(events) -> RefinementView` | see 3.3 |
| `isQuestion(from)` = kind `own` and text trimmed ends with `?` | |
| `changeSentence`, `chipLabels`, `refLabel`, `partOf`, `displayRef`, `stepRef`, `REF_PATTERN` | UI + patch helpers (3.3) |
| `latestHtmlMockup(db, recordId)`, `addMockupVersion(db, recordId, previous, html)` | see 4 |
| `parseRefine(raw)` | first `{` .. last `}` substring; JSON.parse; zod; errors -> `RefineOutputInvalid` with message `"The model answer is invalid at <path>: <msg>"` |
| `systemOf(ctx)`, `contextOf`, `messageOf(from)`, `SYSTEM`, `MAX_TURNS=6`, `MAX_DECISIONS=12` | prompt builder |
| `applyBriefPatch(record, patch) -> {fields, marks, mockup}`, `changesOf`, `refsOf`, `PatchRefused` | pure |

Caller: `app/(app)/(shell)/tickets/refine-actions.ts`: `turnFor` -> if status `rewrite` then `decide(recordId, person, {ask:'brief', choice:'request-changes', seq, note:"The owner answered in a way that changes the ticket: <reply>"})` else `mirrorRefined`. `refineDeps`: model = gateway model (or fake model if `BAUHERR_E2E_FAKE_FORGE=1`), `writesMockups` from `mockup-setting`.

### 2.3 requests
| Symbol | Behaviour |
|---|---|
| `createDraft(db,{conversationId,workspace,product,createdBy})` | INSERT `request_drafts` state `open`, data=`emptyDraft()`, `ON CONFLICT (conversation_id) DO NOTHING` |
| `loadDraft(db, conv, lock=false)` / `saveDraft(db, conv, {state?,data?,issueNumber?,recordId?})` | `coalesce` partial update, bumps `updated_at`; `FOR UPDATE` optional |
| `takeTurn(payload, {model, skill(), similar?}, {conversationId, text, fileIds})` | draft must exist and be `open` (`RequestInvalid`). tx: `appendMessage` user. If first turn (`!offered && rounds===0`) and `offerSimilar` finds a match -> save `offered:true, offer, questions:[]`, append assistant message `This looks like the open request "<title>" (#<n>). Do you want to join it instead of sending a new request? Say what you need if it is different.`; stop (no LLM). Else LLM turn (4.x below). |
| `chooseType`, `closeRequest`, `joinExisting(deps{writer.commentOnIssue}, conv, role)` | `openDraft` guard (missing -> `This request does not exist.`; not open -> `This request is already finished.`). choose: sets `type`, `typeConfirmed=true`, `answer=null`, `questions=[]`. close: state `closed`. join: needs `offer` else error; `commentOnIssue({workspace,product}, offer.number, "<Another product owner|The Bauherr> has the same request: <inertBlock(title||summary)>")`; looks up existing record of same product with `source_number=offer.number`; save state `joined`, `data.joined=offer`, `issueNumber`, `recordId?` |
| `sendRequest(payload, {writer{openIssue,commentOnIssue}, origin, key}, {conversationId, reporter, role}) -> {issueNumber, recordId}` | one tx with `pg_advisory_xact_lock(hashtext('request'), conversationId)`, `loadDraft(...FOR UPDATE)`. If already `sent` with ids -> return them (idempotent). `sendableType`: state open, type set, type != question, `readiness.complete` else `RequestInvalid`. `writer.openIssue(where,{title, body, reference:'bauherr-request-<conv>'})`; `sourceOf` first `ticket_sources` row of product (else `This product has no repository yet: connect one first.`); `createRecord(type, source{forge,repo,number,reporter,reporterRole:role,external: role==='product-owner', backlog:false})`; if no events -> append `intake.accepted`; save draft `sent`. Note: forge write happens inside the DB tx. |
| `titleOf(draft)` | `inert(data.title || first non-empty field || 'New request').slice(0,120)` |
| `bodyOf(draft, files, origin, key, role)` | `Type: <TYPE_WORDS>`, `Requested by <a product owner|the Bauherr> in Bauherr.`, `## Summary` (inertBlock summary or title), `## <label>` per filled field (FIELDS order), `## Files` list; images as `![name](url)` else `[name](url)` |
| `draftView(db, conv) -> DraftView|null` | state,type,typeWord,title,fields[{key,label,value}],missing[labels],complete,questions,files,offer,joined,answer,issueNumber,rounds |
| `readiness(type, fields)`, `FIELDS`, `TYPE_WORDS`, `fieldKeys`, `MAX_QUESTIONS_PER_ROUND=3`, `MAX_ROUNDS=2` | see 3.5 |
| `similarOpen(where, text)` | words = lowercase split on `[^a-z0-9äöüß]+`, len>=3, minus STOP set `that this with from have does what when they them there the`. For each open non-gone issue of product: shared = their-title words in mine; score = shared/theirs.size; accept only `shared>=3 && score>=0.6`; best score wins -> `{number,title,url}` |
| `requestConversation(ws, recordId)` / `findRequestConversation` | conversation with title `Request <recordId> comments`, `record_id`, workspace; create if missing |
| `postComment(input)` | tx: conversation must equal `findRequestConversation` else `CommentRefused('This conversation does not belong to the request.')`; `fileIds.length > MESSAGE_FILES_MAX(10)` -> `CommentRefused('Too many files in one comment.')`; `appendMessage` role user; append `request.commented {messageId, author, role, text, files: distinct fileIds count}` actor `owner` (role bauherr) or `reporter` (product-owner) with `actorId` |
| `commentsOf(db, recordId, events)` | request.commented events + files joined by `message_id` |
| `commentFileUrl(f)` = `/api/conversations/<conv>/files/<id>` | |
| `commentOnRequest(deps{payload,forge?,origin,key}, comment)` = `postComment` then `sendToIssue` | |
| `sendToIssue(deps, comment, messageId)` | no forge -> return. `mirrorItem` for record's issue; none -> return. Body via `issueCommentBody`. `forge.commentOnTicket({recordId,itemId},{key:String(messageId), body})` (key = idempotency); on error append `forge.write.failed {kind:'comment', target:{repo,number}, reason:"Comment message <id>: <err>"}` actor factory (swallowed; retry reuses key) |
| `issueCommentBody({author|null, role, text, files, picture})` | `Comment by <inertBlock(author) (product owner|Bauherr) | A product owner | The Bauherr> in Bauherr:` + inert text + `Files:` list + `Picture it refers to: [caption](url)`. Author always `null` at present (no email leak); picture = latest `plan`/`ready` story event image via `requestStory`. |
| `unseenComments(db, recordId)`, `handOver(payload, recordId, runId)`, `markDelivered(payload, recordId, runId, comments)` | given = max `through` of `run.comments.delivered`; unseen = `request.commented` with `event.id > given`. `handOver` (locked tx) reads and appends `run.comments.delivered {runId:String, through:last.id, count}` actor factory; no event when empty. Used by run/pack.ts, run/beat.ts, jobs/runner/work.ts, jobs/runner/workdir.ts |
| `inert(text)`, `inertBlock(text)` | collapse whitespace; insert U+200B after `@`; insert U+200B after closing keywords (`close(s|d)`, `fix(es|ed)`, `resolve(s|d)`) when followed by `\W+\S*(#\d|https?:)`. Block: per line `inert` + backslash-escape `\ ` * _ { } [ ] ( ) < > # ! | ~ &` + escape list starters `- + = 1.`/`1)` |
| `fileToken/tokenFits/publicFileUrl`, `pictureTokenFits/publicPictureUrl` | HMAC-SHA256(key, `request-file:<conv>:<file>` / `request-picture:<record>:<attachment>`) base64url; compare with timing-safe equal after length check; URL `<origin>/api/request-files/<conv>/<file>/<token>`, `<origin>/api/request-pictures/<record>/<attachment>/<token>`. Key = `secret('PAYLOAD_SECRET')` (must be replaced by an own secret in Rust). |

Route layer (not in scope but contract the port must serve): `POST /api/requests {workspace?, product}` -> 201 `{id}` (new conversation titled `New request` + draft); `GET /api/requests/:id` -> `{messages, draft}` (404 if none); `POST /api/requests/:id` body `{action: message|type|send|join|close ...}` returns same state; errors: `RequestError` -> 400 `{error}`, `ModelUnavailable|WriteError` -> 502, `UploadRefused` -> its status. Role of poster: `isProductOwner(person)` -> `product-owner` else `bauherr`. Public file/picture routes verify HMAC token.

## 3. State machines and invariants

### 3.1 Intake outcome (modules/intake/module.ts)
Result schema (LLM output): `{outcome: accepted|needs-info|duplicate|not-planned|not-a-bug|disputed, type: TYPES, reason (trim 1..300), questions? (1..5 of {text<=200, suggested<=200}), duplicateOf? (int>0)}`. Rules: `questions` present iff `needs-info` ("give 1 to 5 questions exactly for needs-info"); `duplicateOf` present iff `duplicate`. Text fields `trim().min(1)`.
| outcome | patch | events | effects |
|---|---|---|---|
| accepted, type!=question | `{type}` | `intake.accepted` | none |
| accepted, type=question | `{type}` | `intake.closed {reason:'answered'}` | `question` comment `Answer: <reason>`; plus `close` `completed` if `config.autoClose` |
| disputed | `{type}` | `intake.disputed` | none |
| needs-info | `{type}` | `intake.asked {round: state.reporter.rounds+1}` | `question` body = `questionsBody(round, questions)` |
| duplicate | `{type}` | `intake.closed {reason:'duplicate'}` | `question` `Closing as duplicate of #<n>: <reason>`; `close` forge reason `duplicate` if autoClose |
| not-planned | idem | `intake.closed {reason:'not-planned'}` | `question` `Closing as not-planned: <reason>`; `close` `not_planned` if autoClose |
| not-a-bug | idem | `intake.closed {reason:'not-a-bug'}` | `Closing as not-a-bug: ...`; `close` `not_planned` if autoClose |
Note: when the factory creates a ticket itself (readiness check present or `sendRequest`) the record starts with `intake.accepted` already, skipping the LLM.

### 3.2 Reporter waiting (timing.ts)
States via `fold`: `reporter.waiting` (set by `intake.asked`, cleared by reporter reply, outside this scope), `reporter.reminded` (once per round, reset per round: test "reminds again in the next question round"), `reporter.rounds`. Event `reporter.reminded` at `>=7d` (default `reporter_remind_days`), `reporter.silent` at `>=21d` (`reporter_silent_days`), measured from `questionPostedAt`. Silent wins when both are due. Ordering: event appended in the locked tx first, forge comment second (best effort, failure swallowed, so the reminder is recorded even if forge write fails; observing product writes nothing to forge but still records, via `postQuestion` handling). After `silent`, `advance` runs the engine (ticket moves on).

### 3.3 Intake sweep ordering (jobs/intake.ts, schedule from caller, concurrency key `intake-sweep`, retries 0)
`enterIssues` -> `reactToOpenRecords` -> `remindReporters` -> `resumeParked(null)` -> `sendHeld`. Also after every sync (`afterSync`): `enterIssues` then `reactToItems(itemIds)`. Idempotency: `loadCandidates` excludes issues that already have a record; `createRecord` returns the existing record for an existing source key; events only appended when the record has none; `taken` set dedupes adoptions in a batch; `advance` is expected to be idempotent.
Budget invariant: 24h rolling window (`DAY_MS = 86_400_000`), counts only records with `source.external=true` (the budget counts records already created plus those admitted in this batch); default `outside_issues_per_day ?? 5`; trusted/factory-asked issues never counted.
Backlog invariant: `source.backlog` = issue created before `products.connected_at` (first repo connected; `markConnected` only sets once).
Adoption invariant: only PR open, non-draft, not bot, trusted author, opened BEFORE connect, exactly one open linked issue with no record and no excluded label; record starts with `pull.adopted` and type `change`; `source.adopted.pr` set; only when the source has been imported (`imported_at` not null) so an issue never becomes a second fix.
Pacing: backlog Brief limit default 5 per product; a slot is taken by a backlog record in stage brief that either shows Brief card (`card.card='brief'`) or has a brief run queued/claimed. The record being tested is excluded (`r.id <> self`). `resumeParked` wakes at most one parked record per product (lowest `rank`, then `id`).

### 3.4 Refine turn
Events: `brief.refined {from, reply, status, topics, refs, marks, changes, asked?, mockup?}`, `brief.refine-failed {from, reason, unreachable?}`. Window: only events after the last `brief.submitted` or `brief.changes-requested` (`currentOf`).
View projection (`refinementOf`): iterate window; each event's pin (from.pin) is stored in a map by `n` (also for failed); failed entries are removed when a later successful turn has the same source (`sameSource`: same pin n, else same decisionId); `marks` and `topics` are those of the LAST refined event; `changes` = unique concatenation of all `changes`.
LLM output: `{reply 1..500, status ask|done|rewrite, topics <=8 of 1..60 (default []), patch (default {}), refs <=6 (default []), next? {ref, why<=300, question<=200, options 2..4 {label<=80, detail<=300?}, recommended int 1..4}}`. Cross rules: `ask` needs `next`; non-ask must not have `next`; `recommended <= options.length`; `rewrite` must have empty patch.
Decision settle (`settle`): status != ask -> as is; status ask and any open (unanswered) decision -> stays ask, NO new question added; decisions >= 12 (`MAX_DECISIONS`) or no `next` -> status turns to `done`; else append decision `d<max+1>` with option ids `a,b,c,d`, `recommended = OPTION_IDS[recommended-1]`, `part = next.ref`, `why`. Event `asked` = new decision id. `done` forces `topics: []`.
Patch rules (`applyBriefPatch`): order goal, criteria, plan, outOfScope, risk, then mockup mark. goal: only when changed (<=300 chars) -> mark changed with old text. Criteria: `change` by id (must exist, else `PatchRefused "<id> is not a criterion of this Brief: name an existing criterion."`), `remove` by id (must exist), `add` (<=3, status `open`, `proof: []`, id = `c<max+1>` computed over current+kept so ids are never reused within the patch). Plan/out: positions 1-based <=7, any n > length -> `PatchRefused "Item <n> of <part> does not exist: name an existing item."`; removed items produce ref `<part>-removed-<n>`; change refs use new position (`step<k>` or `out`); added get refs at the end. Risk: whole object replace, always mark `risk` changed, old = previous rollback. Line max 160 chars. Limits stated in prompt: at most 7 criteria and 7 plan steps (NOT enforced in code beyond per-op limits: add<=3, change/remove<=7 — gotcha).
Marks `{part: goal|mockups|flow|criteria|plan|risk|out, ref, kind: changed|added|removed, old?}`; `changesOf` -> strings `"Changed: <label>"`, `"Added: ..."`, `"Removed: ..."`; `refsOf` = unique refs of non-removed marks; stored refs = unique(`pin<n>` of from.pin, model refs, mark refs).slice(0,6).
Refs grammar: `^(goal|risk|out|mockups|flow|c[1-9][0-9]*|step[1-7]|pin[1-9][0-9]*)$`. Labels: goal Goal, risk Risk, out `Out of scope`, mockups Mockup, flow Flow, `step<n>` `Plan step <n>`, `pin<n>` `Mockup, pin <n>`, `c<n>` upper-cased. `partOf`: step->plan, pin->mockups, `c...`->criteria, fixed names -> themselves, default goal. NB `partOf` checks `startsWith('c')` before fixed names so a `risk`... does not start with c; ok but fragile.
`changeSentence`: empty -> `Nothing open. The Brief stands as drafted.`; else `Nothing open. Since the first draft: <n added>, <n changed>, <n removed>.` (parts only when >0, order Added, Changed, Removed).
Version/locking: prompt uses a snapshot, persist re-reads under `inLockedRecord` and refuses on version mismatch (turn is recorded as failed, owner can Retry). Mockup new version: `addMockupVersion` inserts a new attachment row (same run, `stage=brief`, `kind=mockup`, caption copied) with random `token_hash`, `lease_hash='refine'`, `expires_at=now()`; id stored in event `mockup`.
Prompt contract (port verbatim; see context.ts lines 8-47): system text is the `SYSTEM` array + `MOCKUP_ON`/`MOCKUPS_OFF` line + `Ticket facts:\n<JSON>` where JSON = `{ticket:{number}, brief:{goal,criteria[{id,text,verify}],plan[{n,text}],outOfScope[{n,text}],risk,mockup?}, decisions[{id,part|null,question,options[{id,label,detail}],recommended,answer|null (text ?? answer)}], turns: last 6 of {owner,factory}, room: max(0, 12 - decisions)}`. User message: pin: `Comment on mockup pin <n> (at <x> % across, <y> % down): <text>`; else `My answer to question <decisionId>: <text>` or `My question, not an answer, at question <id>: <text>` when `isQuestion`.

### 3.5 Request draft (request_drafts.state)
`open -> sent | joined | closed`; terminal states reject message/type/join/close (`This request is already finished.`/`This request is closed: start a new one.`). `sent` re-send is idempotent (returns saved ids). `joined` records `data.joined`.
Per type required fields (FIELDS key -> label):
- bug: happened "What happened"; expected "What was expected"; steps "Steps to reproduce"; where "Where"; frequency "How often"
- change: who "Who needs it"; problem "What they are trying to get done, and what is in the way"; acceptance "How they will know it works"
- question: question "The question"
- chore: what "What exactly"; where "Where"
`TYPE_WORDS`: bug `Something is broken (bug)`, change `Something new or different (change)`, question `A question`, chore `A routine request`. A question cannot be sent (answered in chat, `answer` stored; `answer = reply.answer ?? reply.reply` for type question).
Turn rules (`takeTurn`): 1) user message stored in its own tx. 2) similar offer first turn only. 3) LLM: system = `skill()` + `\n\n## The draft now\n\n` + `contextOf` JSON `{type, typeConfirmed, rounds, title, fields, fieldsPerType{type:[keys]}, missing[keys]}`; turns = all conversation messages with `[attached: names]` suffix. Reply schema `{reply 1..1500, type, confirm<=200?, title<=120 (def ''), summary<=400 (def ''), fields (record), questions[] (def []), answer<=1500?}`. If parse fails with `RequestError` -> ONE retry with the raw answer + user line `RETRY_LINE` (`Your last reply was not valid: answer with one JSON object only, at most 3 questions, each with options and one suggested option.`). Round check (`acceptRound`): empty ok; `rounds >= 2` with questions -> in `checked` this is not an error but `refused=true` (questions dropped, `OUT_OF_QUESTIONS` suffix `" I have asked all the rounds I may: the card on the right lists what is still missing, and you can add it in your own words."` appended only when readiness incomplete); questions > 3 -> `QuestionsRefused` (triggers the retry); suggested not in options -> `QuestionsRefused`. 4) `apply`: `type = typeConfirmed && data.type ? data.type : reply.type`; fields merge: non-empty trimmed reply values for keys valid for the type override; `stillMissing` keeps questions whose `field` is a key of the type and still missing; `problemFirst`: for type change, rounds==0 and `problem` missing -> force question `PROBLEM_QUESTION` (field `problem`, text `What are you trying to get done when you need this, and what is in the way today?`, options `A task takes too long by hand` / `Something is missing for a customer` / `Something else`, suggested the first) at index 0, max 3. `rounds += min(asked.length, 1)` (a round counts once per turn that asks). Message = optional `confirm\n\n` (only when type changed and `confirm` set) + reply + optional closing. `title`/`summary` keep old when reply empty.
Question schema: `{field 1..40, text 1..200, options 2..4 of 1..80, suggested 1..80}`.

## 4. Persisted data

| Table / collection | Fields used here | Notes |
|---|---|---|
| `records` | `id, workspace_id, product_id, stage, parked, waiting_on ('reporter'), rank, created_at, source_forge, source_repo, source_number, card (jsonb: .card brief/..., .seq), data jsonb (.source{forge,repo,number,reporter,reporterRole?,external,backlog,readiness?,adopted?{pr}}), version` | created via `createRecord`, patched via `patchRecord` with expectedVersion; `record` jsonb has `goal, criteria[], plan{steps[]}, outOfScope[], risk{door,areas,rollback}, decisions[], type, source` |
| `record events` (via `appendEvent/readEvents`) | types: `intake.accepted`, `intake.asked{round}`, `intake.closed{reason}`, `intake.disputed`, `reporter.reminded`, `reporter.silent`, `pull.adopted{pr,headSha,patchId}`, `brief.refined`, `brief.refine-failed`, `brief.submitted`, `brief.changes-requested`, `request.commented{messageId,author,role,text,files}`, `run.comments.delivered{runId,through,count}`, `forge.write.done{kind}`, `forge.write.failed{kind,target,reason}` | actor values: `factory`, `owner`, `reporter` (+`actorId`); events carry monotonically increasing `id` and `createdAt` |
| `products` | `connected_at timestamptz`, `intake_excluded_labels text[]`, `outside_issues_per_day int`, `backlog_brief_limit int`, `reporter_remind_days int`, `reporter_silent_days int`, `updated_at` | |
| `mirror_items` | `id, workspace_id, product_id, source_id, repo, number, kind(issue|pr), state(open|closed|merged), title, url, body, author, author_trusted, author_is_bot, labels text[], assignees text[], forge_created_at, gone_at, closes jsonb (issue numbers), draft` | read-only here |
| `mirror_comments` | `item_id, author, body, forge_created_at` | |
| `ticket_sources` | `id, connection_id, product_id, workspace_id, repo, imported_at` | |
| `connections` | `id, kind enum(github|gitlab)` | |
| `workspaces` | `id, archived_at` | |
| `stage_runs` | `record_id, stage, status (queued|claimed|submitted), id` | |
| `instance_state` | `key = 'readiness-tickets:'+productId`, `value` jsonb map `{checkKey: issueNumber-as-text}` | marks factory-created readiness tickets |
| `attachments` | `id, workspace_id, record_id, run_id, stage, kind('mockup'), caption, content_type('text/html'), byte_size, sha256, content (base64 text), token_hash, lease_hash, expires_at` | mockup versions (max 1 MiB, `HTML_MAX_BYTES`) |
| `request_drafts` | `conversation_id (unique), workspace_id, product_id, state, data jsonb DraftData, issue_number, record_id, created_by, created_at, updated_at` | DraftData: `{type|null, typeConfirmed, title, summary, fields{}, rounds, questions[], offered, offer|null{number,title,url}, joined|null, answer|null}` |
| `conversations` | `id, workspace_id, record_id, title ('New request' / 'Request <id> comments')` | |
| `conversation_files` | `id, conversation_id, message_id, name, content_type, byte_size` | |

## 5. Config
- `BAUHERR_EVAL_GATEWAY_URL`, `BAUHERR_EVAL_GATEWAY_KEY`, `BAUHERR_EVAL_MODEL`: required by the intake eval, otherwise error `The Intake eval needs <names>. Set them and run again.`; `THRESHOLD = 0.8`.
- `BAUHERR_E2E_FAKE_FORGE=1`: wires fake refine model (`assertFakeAllowed`).
- `PAYLOAD_SECRET`: HMAC key for public file/picture URLs (via `secret()`), `publicUrl()` (OIDC origin) as link origin.
- Per product defaults (hard-coded fallbacks): `outside_issues_per_day` 5, `backlog_brief_limit` 5, `reporter_remind_days` 7, `reporter_silent_days` 21, `intake_excluded_labels` []. Constants: `MAX_TURNS 6`, `MAX_DECISIONS 12`, `MAX_ROUNDS 2`, `MAX_QUESTIONS_PER_ROUND 3`, `SIMILAR_LIMIT 5`, `MESSAGE_FILES_MAX 10`, `OWN_ANSWER_MAX` (in `answers`), `HTML_MAX_BYTES 1 MiB`, model prompt chosen via `requestSkill()` (Memory skill text) and gateway model per workspace (`RetroModel(workspace, system, turns[]) -> string`).
- `config.autoClose` (per-module/run config via `deps.configFor(id)`), used by intake module.
- Sweep schedule: injected into `intakeSweepTask(schedule)`; Payload job slug `intake-sweep`.

## 6. Coupling to be replaced
Payload/Next/Node:
- `payload.db.drizzle.execute(sql...)` and `drizzle.transaction` everywhere (SQL is plain, port to sqlx; uses `jsonb_build_object`, `jsonb_array_elements_text`, `LATERAL jsonb_each_text`, `pg_advisory_xact_lock(hashtext('request'), id)`, `FOR UPDATE`, `DISTINCT ON`). `Conn = {db:{drizzle}}` abstraction -> sqlx `Executor`/transaction.
- `@payloadcms/db-postgres` `sql` template; Payload `TaskConfig` (`jobs/intake.ts`) -> tokio interval worker with a single-flight lock.
- `node:crypto` (`createHmac`, `timingSafeEqual`, `createHash`, `randomBytes`), `Buffer` base64.
- `zod` schemas as validation and error source (messages are user-visible via `RequestInvalid`/`PatchRefused`) -> serde + manual validation producing the same messages.
- Server actions (`refine-actions.ts`) + `revalidatePath` -> JSON API endpoints; route handlers `/api/requests*`, `/api/request-files`, `/api/request-pictures`.
Other areas called: engine (`advance`, `fold`, `foldOptions`, `lifecycle`, `MayStartFn`, `AdvanceDeps`), `record/store` (`createRecord`, `appendEvent`, `readEvents`, `readRecord`, `patchRecord`), `conn.inLockedRecord`, `forge/writer` (`openIssue`, `commentOnIssue`, `commentOnTicket`, `postQuestion`), `forge/disclosure.DISCLOSURE`, `mirror/search.similarItems`, `effects` (`runEffects`, `mirrorItem`), `decide`/`answers`/`decisions` (`mayDecide`, `storeAnswers`, `OWN_ANSWER`), `retro/model` (`RetroModel`, `ModelNotConnected`), `conversations/store` (`appendMessage`, `listMessages`, `createConversation`), `readiness/tickets` (`READINESS_KEY`), `views/request-story`, `attachments/image` (`HTML_TYPE`, `HTML_MAX_BYTES`), `deferred.sendHeld`.
Callers into this scope: `jobs/intake.ts`, `jobs/engine-deps.ts` (`pacing`), `jobs/runner/work.ts`, `jobs/runner/workdir.ts`, `core/run/pack.ts` + `beat.ts` (comment handover, facts), `core/views/ticket.ts` + `classified.ts` + `mirror/react-store.ts` (posted, facts, classify), `app/(app)/lib/product-handlers.ts` (`markConnected`), UI pieces (`HeldItem`, `REQUIRED_FIELDS`, `INTAKE_LABEL`, `RefinementView`, `PinView`, ref helpers, `DraftView`, `RequestComment`).

## 7. Reduce candidates
| Item | Evidence | Conf. |
|---|---|---|
| `evaluateIntake` / `modules/intake/eval/*` runner | `grep` shows only `tests/intake-eval.test.ts` imports eval; no script supplies an `Ask` against a gateway; env `BAUHERR_EVAL_*` read nowhere else (the real driver, if any, lives outside the grep roots). Keep cases + THRESHOLD as a Rust test fixture only if an eval driver exists, else drop | medium |
| `REF_PATTERN` / `PARTS` / `FIXED` entry `flow` | prompt allowed refs list excludes `flow`; no producer of `flow` marks in patch.ts | medium |
| `mirror.ts` (`mirrorRefined`) | 9-line wrapper; merge into refine turn service | high |
| `core/intake/held.ts` | wrapper around `classify` + filter; fold into the board query | medium |
| `RequestModel` alias | `type RequestModel = RetroModel` in turn.ts; alias only | high |
| duplicate "similar" logic | `requests/similar.ts` (word overlap, in-memory) vs `mirror/search.similarItems` (used by intake facts and ticket view) | medium |
| duplicate HMAC token funcs | `fileToken`/`pictureToken` identical but for prefix; one `sign(kind, a, b)` suffices | high |
| duplicate `filesOf` | `requests/store.ts` (by conversation) and private `issue-comment.ts` (by message); different queries, same table | low |
| two `NewComment` types | `comments.ts` (input) vs `handover.ts` (`type NewComment = RequestComment`) | high |
| two `IntakeFacts` types | `select.ts` (`admittedTodayByAuthor`) vs `facts.ts` (missing/similar/rounds) | high |
| `loadCandidates` + `loadAdoptions` | near-identical big joins (mirror_items, workspaces, products, ticket_sources, connections) | medium (unify as one candidate load) |
| `issueCommentBody` author param | caller always passes `author: null`; branch with author formatting is unreachable | high |
| `joinExisting` record lookup | only in `joined` state; `recordId` optional; could be derived | low |
| `AUTHOR_WORDS`/`WHO_JOINS`/`NAMELESS`/`ROLE_WORDS` role-word tables | four maps for two roles | medium |
| `Items`/`Applied` name collisions and reduce-chain `[withGoal,...]` | patch.ts could be one function | low |
| unreachable `QuestionsRefused` for rounds >= MAX_ROUNDS | `checked` pre-empts `acceptRound` when rounds>=2 and questions>0, so that branch of `acceptRound` is only hit directly by tests | medium |
| `Math.round(THRESHOLD*100)%` etc | trivial | low |
| bullet "Max 7 criteria/steps" | prompt-only, not code-enforced | (see gotchas) |

## 8. Tests the port must keep (apps/server/tests)
Intake: `core/intake-select.test.ts` (enter trusted; skip even with label; hold outside w/o label; enter with label; hold over budget per author; budget not applied to trusted), `core/intake-enter.test.ts` (one record however often; no record for skipped; backlog + external flags; hold list with reason; label admits and drops from held; daily budget per outside author and "over budget" hold; only last 24h counted; observing product writes nothing to forge; same issues re-synced do not re-enter), `core/intake-connected.test.ts`, `core/intake-someday.test.ts` (someday label excluded; enters once after label removal; entered ticket untouched when label added later), `core/intake-adopt.test.ts` + `core/intake-adopt-enter.test.ts` + `core/adopted-flow.test.ts` + `core/adopted-path.test.ts` (adopt rules, one record, not after connect, two issues skipped, oldest PR wins, observing product, not before import complete), `core/intake-facts.test.ts` (missing fields, labelled lines, rounds pairing, similar top 5, loadIntakeFacts), `core/pacing.test.ts` (5 slots, sixth parked with reason, non-backlog never parked, run in flight counts, product limit, resume lowest rank), `core/views-someday.test.ts`, `core/runner-forge-outage.test.ts`, `core/reporter-due.test.ts` (quiet<7d, remind once at 7d, silent at 21d, product settings, not waiting), `core/reporter-remind.test.ts` (comment once per round, next round again, silence, observing product records only), `core/deferred-flow.test.ts`, `core/modules.test.ts`/`modules-harness.ts`/`ticket-scenario.ts` (intake module outcomes), `intake-eval.test.ts` (12 cases cover 6 outcomes; 9/12 fails, 10/12 passes; fix-turn accounting; missing env named), `core/readiness-flow.test.ts`, `core/blocked-flow.test.ts`, `core/stacked-ship-flow.test.ts`.
Refine: `core/refine-flow.test.ts` (answer stored + patch applied + next question; done asks nothing; no new question while one open; model failure keeps answer and Retry works; unreachable only when no model connected; own question goes to model; missing criterion = failed turn changing nothing; non-JSON = failed turn; answer to non-open question refused; approve moves to Build; status comment shows refined goal; no forge write while first Brief refined; pin numbering + new mockup version + marked; HTML ignored when connection does not write mockups; stale mockup comment refused; discard/archive), `core/refine-output.test.ts`, `core/refine-patch.test.ts` (criterion ids never reused, plan numbering after removals, empty patch no-op, refusal of unknown ids, labels like chips); UI: `tests/ui/inbox-brief.test.ts`, `inbox-honest.test.ts`; e2e `brief-chat.spec.ts`, `brief-grill.spec.ts`, `brief-mockup.spec.ts`.
Requests: `core/requests-flow.test.ts` (complete without question -> Send creates issue; asks problem first for solution-shaped change; no third round + suggestions on each question; 4 questions retry once then refuse; send twice = one issue + one ticket with disclosure/type/summary/files; incomplete refused with missing list; similar offered before first question, join creates no issue; role wording; inert join title; question answered/closed/turn into bug), `core/requests-rules.test.ts`, `core/requests-markdown.test.ts` (@mention break, markdown escape, file name cannot make link), `core/request-comments.test.ts` (no state change; story and ticket comments; wrong conversation refused; one forge comment per comment incl. retry; failure recorded with message id and delivered once; no email in comment; cannot mention/close/link/inject), `core/comments-to-agent.test.ts` + `core/runner-comments.test.ts` (delivery exactly once, locked tx read, left-over comments next run, hostile text as data), `core/request-status.test.ts`, `core/request-story.test.ts`, `core/stop-run.test.ts`, `request-new-guard.test.ts`, `request-page-guard.test.ts`, `requests-bauherr-access.test.ts`; e2e `request.spec.ts`, `request-comments.spec.ts`, `request-story.spec.ts`, `requests-bauherr.spec.ts`, `requests-page.spec.ts`.

## 9. Gotchas and open questions
1. Forge write (`openIssue`) occurs inside the DB transaction of `sendRequest`; a later failure rolls back the record but the issue exists. Recovery relies on `reference: bauherr-request-<id>` on the forge (writer must dedupe by it). Rust design: keep reference-dedupe contract; advisory lock key `(hashtext('request'), conv)`.
2. `classify` budget count: DB count of already created external records in the last 24h + in-batch increments; per product map is overwritten by `set` after `bump`. Ties to `source.external`, i.e. `external = !authorTrusted`; factory-asked tickets count as trusted.
3. `asFactoryIssue` only mutates trust for classification; the record still gets `external: !candidate.item.authorTrusted` computed from the mutated candidate (so false).
4. `enterIssues` advances after each record, outside the create tx; a crash between leaves a record that `reactToOpenRecords` must pick up.
5. `refineTurn` is non-transactional between `prepare` and `persist`; optimistic concurrency via `record.version`. Failure events use `payload` (no tx) so they survive.
6. `isQuestion` is a text heuristic (`endsWith('?')`) on `own` answers only; model prompt depends on it.
7. `mockup` attachments store HTML as base64 text in `content`; new versions reuse `run_id` of the latest submitted brief run; token/lease columns are filler (`lease_hash='refine'`). Decide new schema (bytea or text) and drop the fake token columns.
8. Prompt claims "at most 7 criteria / 7 plan steps" but the code does not enforce totals; `step[1-7]` ref pattern implies the limit. Decide whether to enforce in Rust (would be a behaviour change).
9. `partOf` order bug risk: refs are matched with `startsWith('c')` after step/pin, so only criteria `c<N>` hit; keep a strict parser in Rust.
10. HMAC key is `PAYLOAD_SECRET`; the Rust port needs a dedicated secret and URL compat only for already-posted forge comments (old links would break; open question: keep old key via env for a transition?).
11. `sendToIssue`/`forge.write.failed` on failure with the message id as idempotency key `String(messageId)`: writer must treat key as unique-per-ticket.
12. `unseenComments` compares by event id (`event.id > given`) using the max `through`; ids must stay monotonic across the migration (events import must keep ids or remap `through`).
13. `reporterDue` uses `Date.parse` of ISO strings; stored `createdAt` must stay a timestamptz with ms precision.
14. `loadIntakeFacts` parses GitHub-style issue form headings (`### What happened`) and labelled lines (`Label: value`); `LABEL` regexp `^(?:[-*]\s*)?\**([^:*\n]{2,40}?)\**\s*:\s*\**\s*(.*)$`, `HEADING` `^#{1,6}\s*(.+?)\s*#*$`, EMPTY `^_?no response_?$`i. Port regexes carefully (Rust `regex` has no lookahead: `CLOSING` in markdown.ts uses `(?!\u200b)` and `(?=...)`, needs `fancy-regex` or a hand parser).
15. `inert` closing-keyword regex relies on lookahead as noted; the `@` escape uses lookahead `(?!\u200b)` to be idempotent.
16. Open: LLM transport for refine/requests is `RetroModel` (gateway); the Rust port needs one `LlmClient` trait with `ModelNotConnected` distinguishable from other errors (used for `unreachable`).
17. Open: observing-product semantic ("writes nothing to forge") lives in `ForgeWriter`, not here; every call site here relies on it.
18. Open: whether the intake eval should run in the port (needs gateway); if not, delete `modules/intake/eval` and its test.
19. Open: `backlog` limit and `intake_excluded_labels` etc. are product columns; the reduced schema must keep them (or move to a settings JSON) -- other areas (UI IntakeSection) edit them.
20. SQL reads `r."source_forge"/"source_repo"/"source_number"` columns as well as `data->'source'`: the records table duplicates source in columns and JSON; pick one in the new schema (columns indexed for the `LEFT JOIN records` in `loadCandidates`).
