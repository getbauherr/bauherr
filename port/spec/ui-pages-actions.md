# Spec: ui-pages-actions

Scope: `apps/server/src/app/(app)` except `components/` (routes, layouts, pages, `lib/`, server actions, `auth/oidc`, `login`, `hooks`, root layout). Paths below are relative to `apps/server/src/app/(app)/` unless stated. `core/*` = `apps/server/src/core/*`, `lib/*` outside this dir = `apps/server/src/lib/*` (written `src/lib/`).

## 1. Purpose and file inventory

Purpose: every authenticated UI page (RSC, `force-dynamic`), the 69 server actions the React components call, and the pure view-model helpers in `lib/`. In the port: pages become SPA routes + JSON read endpoints; actions become JSON POST endpoints; `lib/*` pure helpers move to SPA (TS) or Rust (see 7).

| Path | Lines | Role |
|---|---|---|
| layout.tsx | 42 | root html: 2 local fonts (Archivo var, IBM Plex Mono 400/500), `tokens.css` (generated, not in git: `scripts/tokens.ts` from `docs/design/tokens.json`), `tailwind.css`, `<Toaster/>`, inline theme script reading `localStorage['bauherr-theme']` in `light|dark` -> `html[data-theme]`; `export const dynamic='force-dynamic'`; title "Bauherr" |
| login/page.tsx | 72 | public sign-in page |
| auth/oidc/login/route.ts | 27 | GET: start OIDC |
| auth/oidc/callback/route.ts | 51 | GET: finish OIDC, set session cookie |
| auth/oidc/callback/account.ts | 63 | `signInAccount`: find/create/sync bauherren account from claims |
| (shell)/layout.tsx | 36 | app shell: person, workspace switcher, counts, holds, version |
| (shell)/page.tsx | 50 | Factory board `/` |
| (shell)/actions.ts | 14 | `moveCard` |
| (shell)/lane-actions.tsx | 40 | `moreCards` |
| (shell)/inbox/{page 29, actions 28, steer 52, layout 1, loading 10} | | inbox |
| (shell)/conversations/{page 20, [id]/page 28, layout, loading} | | conversations |
| (shell)/insights/{page 47, layout, loading} | | insights |
| (shell)/memory/{page 118, document-actions 48, layout, loading} | | memory docs |
| (shell)/memory/retro/{page 22, actions 97, [id]/page 73, [id]/outcome/page 45} | | retro |
| (shell)/releases/{page 54, actions 92, layout, loading} | | releases |
| (shell)/requests/{page 88, actions 71, more-actions 38, new/page 47, [id]/{layout 15, page 55, loading}} | | requests (Product-owner area) |
| (shell)/runs/{layout, [id]/page 26, [id]/loading} | | redirect-only |
| (shell)/tickets/{[id]/page 81, [id]/loading, actions 51, archive-actions 50, refine-actions 77, relation-actions 82, run-actions 89, layout} | | ticket page + actions |
| (shell)/settings/{layout 21, page 7, actions 86, state-action 28, webhook-action 31} + `api-key, audit, bauherren, connections, health, models, products, products/new, products/[id] (page 86, actions 106, alerts 30, connect/page 76), profile (page 51, actions 25), workspace (page 134)` + each `loading.tsx` (5 lines) / `layout.tsx` (1 line) | | settings |
| hooks/use-attachment-src.ts 42, hooks/use-mobile.ts 15 | | client hooks (assistant-ui attachment preview; viewport < 768px) |
| lib/*.ts (71 files, ~5,000 lines) | | see 2 |
| fonts/ (3 woff2 + 2 OFL), tailwind.css 144 | | static assets |

`lib/` by role:
- Session/authz: `session.ts 79, actions.ts 66 (login/logout/selectWorkspace), conversation-access.ts 93, unauthorized.ts, settings-admin.ts`.
- Settings plumbing: `action-context.ts 41, settings.ts 278, settings-diagnostics.ts 79, settings-people.ts 62, *-handlers.ts (bauherren 133, connection 71, product 129, workspace 96), product-sections.ts 115, product-setup.ts, gateway-setup.ts, gateway-ui.ts, git-connections.ts, webhook.ts, models.ts, new-product.ts, url.ts, form-data.ts, mockup-setting.ts`.
- Model wiring: `retro-model.ts 40, refine-model.ts, request-model.ts, steer-model.ts, request-wiring.ts, retro-wiring.ts, fake-{refine,request,retro,steer}-model.ts (e2e only)`.
- View-model/words (pure): `factory.ts 138, board-relations.ts 66, stage.ts 54, ticket.ts 67, ticket-words.ts 99, ticket-result.ts 82, status-words.ts 45, request-words.ts 58, question-facts.ts 46, inbox-{brief 159, decision 167, entries 58, input 42, missing 29, send 6, steer 36, thread 292, words 64}.ts, insights.ts 59, retro*.ts, memory-{checks,diff,scope}.ts, format.ts, risk-sentence.ts, no-session.ts, connect-{phase,prompt}.ts, version.ts, change-tables.ts, chunks.ts, refs.ts, reorder.ts, requests.ts 99, utils.ts`.

## 2. Public surface

### 2.1 Route table

Auth guards (from `lib/session.ts`):
- `requirePerson`: `payload.auth({headers})` -> else `redirect('/login')`.
- `requireBauherr`: person, then `notFound()` (404) if `isProductOwner` or not `isBauherr` (role admin|bauherr).
- `currentWorkspace()`: `requireBauherr` + `workspacesOf(user)` + cookie `bauherr-ws` (slug) -> match else first else null.
- `currentPersonWorkspace()`: like above but allows Product owner (PO); 404 if neither bauherr nor PO.
- `workspacesOf(user)`: Payload `workspaces` where `live` (not archived, `src/lib/workspace-delete`); admin = all live, others = ids in `user.tenants[].tenant`; PO additionally filtered to workspaces with an assignment (`assignmentOf`). Sorted by name. Per-request memoised (`react.cache`).
- Layout guards: `BauherrOnly` (= `requireBauherr`) on conversations, inbox, insights, memory, releases, runs, tickets; `AdminOnly` (= `requireBauherr` + 404 unless `role==='admin'`) on settings/{audit,connections,health,models}; `settings/layout` = `requireBauherr`; `requests/[id]/layout` = person + `requestScope`/`mayOpenRequest`.
- "no workspace" -> `EmptyState` (200), never an error.

| URL | page file | Server data (view/function, params) | Guard / notes |
|---|---|---|---|
| `/login` | login/page.tsx | `getPerson()` (-> `redirect('/')` if signed in); `oidcEnabled()`, `oidcDisplayName()`; `?error=` | public. error codes: `oidc-link`, `oidc-role`, `oidc` -> SSO messages; any other non-empty value = password error (`error=1`). `<form action={login}>` email+password. SSO button -> `<a href="/auth/oidc/login">`; password form in `<details open={passwordError}>` when SSO on |
| `/auth/oidc/login` GET | auth/oidc/login/route.ts | `beginLogin()` -> redirect to IdP; sets cookie `OIDC_COOKIE` (JSON tx; httpOnly, sameSite lax, secure iff publicUrl https, path `/auth/oidc`, maxAge 600) | public. OIDC off -> 404 + `warnIfMisconfigured`. error -> redirect `/login?error=oidc` |
| `/auth/oidc/callback` GET | auth/oidc/callback/route.ts | parse tx cookie, `finishLogin(current,tx)`, `emailOk(claims)`, `signInAccount` | public. ok -> delete OIDC cookie, set `SESSION_COOKIE=signSession(id, sessionVersion??0)` (httpOnly, lax, secure iff https, path `/`, maxAge `SESSION_TTL_S`), redirect `/`. fail -> delete OIDC cookie, redirect `/login?error=<code>` (`oidc` default, `oidc-link`, `oidc-role`) |
| `/` | (shell)/page.tsx | `?show` (all\|you\|working\|stuck\|others, default all via `.catch`), `?product` (int>0), `?relation` (blocking\|blocked), `?group=parent`. `loadFactory(payload,{workspace,product?},boardView)` = parallel `board(...,LANE_PAGE=30,scope)`, `board(parents)` if group, `board(...,0)` if scoped, `stageStats`, `holds`, `somedayCounts`, `productsIn`, `relationCounts`, `capacityOf`; `activeHolds(payload,ws,now)`. Streams via 3 `<Suspense>` (capacity, actions, body) | `currentPersonWorkspace`; PO -> `redirect('/requests')`; no ws -> EmptyState. `<AutoRefresh tables=BOARD_TABLES>` |
| `/inbox` | inbox/page.tsx | `loadInbox(payload,{workspace,now},{you:50,working:0,others:0,done:0})` -> only `you`; rows via `rowOf`; paging via `pagingOf` | BauherrOnly. (`isProductOwner` check in page is dead, see 7). AutoRefresh BOARD_TABLES |
| `/conversations` | conversations/page.tsx | none (workspace id only) | BauherrOnly; no ws -> EmptyState |
| `/conversations/[id]` | conversations/[id]/page.tsx | `conversationWorkspace(payload,id)===workspace.id`, `listMessages(payload,id)` | BauherrOnly; bad id / other workspace -> EmptyState "This conversation does not exist." (200, not 404) |
| `/insights` | insights/page.tsx | `?days` (7\|30\|90, default 30), `?product`; `insightsPage(payload,{workspace,product,days,now})`; `gatewayAnalyticsUrl(env GATEWAY_UI_URL)` | BauherrOnly. `view.time.done===0` -> EmptyState instead of summary/time/cost tables |
| `/memory` | memory/page.tsx | `?scope` (`factory`\|`workspace`\|`product-<id>`), `?product`; `memoryProducts`, `scopeOptions`, `pickScope`; `readDocument`, `documentVersions`, `instructionFilesOf` (product scope only), authors via `bauherren` `id in`; `mayDecide` / admin | BauherrOnly. default scope = first product scope, else workspace. `mayChange`: factory -> role admin; else `mayDecide(person,ws)` |
| `/memory/retro` | memory/retro/page.tsx | `?product,range,tag,from,to,since,error`; `startData(held(),params)` (products with repo, forge tags via `listTags`, `retrosOfProduct`, `rangeOf`, `rangePreview`) | BauherrOnly (via memory layout + `held`). no repo product -> EmptyState |
| `/memory/retro/[id]` | memory/retro/[id]/page.tsx | `loadRetro(payload,ws,id)`, `messagesOf`, `proposalsOf`, `ticketTitles` | `held()`; 404 if no retro or `!retro.opening` |
| `/memory/retro/[id]/outcome` | .../outcome/page.tsx | `loadRetro`, `retro.outcome ?? buildOutcome(payload,who,id)` (side effect: persists), `memoryProducts`, `factoryRepo()`, `day=today ISO` | `held()`; 404 if no retro |
| `/releases` | releases/page.tsx | `?product`, `?refused`; `releasesPage(payload,{workspace,product?})`; `canCheck=isAdmin` | BauherrOnly. branches: no product / `ready===null` (unread) / full |
| `/requests` | requests/page.tsx | `?product`, `?show` (`REQUEST_FILTERS`, default `open`); `readableProducts`, `chosenProduct` (query -> cookie `bauherr-request-product` -> first), `viewerOf`, `requestTotals`, `requestChunk(limit 50)` | `requireRequestsReader` (PO or bauherr else 404). PO + bauherr both |
| `/requests/new` | requests/new/page.tsx | `?product`, `?draft`; `memoryProducts` filtered by `mayOpenRequest`; `loadDraft`, `listMessages`, `draftView` | `currentPersonWorkspace`; resumes draft only if same workspace + `mayOpenRequest` |
| `/requests/[id]` | requests/[id]/{layout,page}.tsx | `requestScope(payload,id)`, `mayOpenRequest(person,scope)`, `requestStory(payload,{workspace,recordId})` | `requirePerson`; 404 on bad id/scope/not allowed/`RecordNotFound`. AutoRefresh TICKET_TABLES |
| `/runs/[id]` | runs/[id]/page.tsx | `runPage(payload,{workspace,runId,withCost:false})` -> `redirect(stageHref(ticket.recordId, run.stage))` = `/tickets/{id}?stage={stage}` | BauherrOnly; missing run/ws -> EmptyState "This run does not exist." (`RunNotFound` caught) |
| `/tickets/[id]` | tickets/[id]/page.tsx | `?stage,proof,handoff`; `ticket(payload,{workspace,recordId})` + `loadTicketRelations` (parallel), `runFeed(view)`, `selectStage`, `waitingStage`, `mayDecide`, `view.canArchive` | BauherrOnly; bad id / `RecordNotFound` -> EmptyState (200). `handoff==='1'`. AutoRefresh TICKET_TABLES |
| `/settings` | settings/page.tsx | none | `requireBauherr` -> `redirect('/settings/profile')` |
| `/settings/profile` | profile/page.tsx | `workspacesOf(user)`, `user.githubLogin` | `requireBauherr` |
| `/settings/api-key` | api-key/page.tsx | `hasApiKey(payload,user.id)`, `listAgentKeys(payload,user,ws)`, `agentSessions(payload,{workspace,owner:Number(user.id),now})`, `publicUrl()` | settings layout. AutoRefresh SESSION_TABLES. works without ws (lists empty) |
| `/settings/audit` | audit/page.tsx | `?actor`; `loadAudit(ws,{actor})` = `human_touches` where workspace, `actor like %escaped%`?? (pattern passed as `like: actor.replace(/[\\%_]/g,'\\$&')`, no wildcards added -> exact-ish), sort `-createdAt`, limit 200 | AdminOnly |
| `/settings/bauherren` | bauherren/page.tsx | `loadBauherren(user,ws)`, `loadAssignable(workspaces)` (admin) | settings layout (not admin-only; non-admin sees list, no forms). non-admin without ws -> `[]` |
| `/settings/connections` | connections/page.tsx | `loadConnections(ws)`, `webhookStates(ws)`, `connectionPresets` | AdminOnly + `isAdmin` re-check |
| `/settings/health` | health/page.tsx | `loadHealth(ws)`, `loadWorkspaceSettings(ws).spend` | AdminOnly |
| `/settings/models` | models/page.tsx | `loadWorkspaceSettings(ws)`, `loadPrices`, `loadGatewayStatus` | AdminOnly |
| `/settings/products` | products/page.tsx | `loadProducts(ws)` | settings layout |
| `/settings/products/new` | products/new/page.tsx | `loadProducts(ws).connections` (github/gitlab) | non-admin -> EmptyState "Ask an Admin to add one."; no connections -> EmptyState link `/settings/connections` |
| `/settings/products/[id]` | products/[id]/page.tsx | `productSettings(payload,{workspace,product})`, `readiness(payload,{...,now})`, `gitConnections`, `alertState`, `forgeCheckNames`, danger zone `recordCountOf` + `blockedBy` | settings layout; non-integer / unknown product -> 404; page renders read-only for non-admin |
| `/settings/products/[id]/connect` | products/[id]/connect/page.tsx | `productSettings`, `firstLook(payload,{...,now})`, `phaseOf` | settings layout; 404 unknown. AutoRefresh SOURCE_TABLES only when phase===2 |
| `/settings/workspace` | workspace/page.tsx | `loadWorkspaceSettings`, `archivedWorkspaces`(admin), `deleteImpact`(admin), `RESTORE_DAYS` | settings layout; with ws=null still renders (new workspace form for admin) |

`loading.tsx` skeletons (client-side nav only; become SPA pending states): conversations, inbox (GroupsSkeleton), insights, memory, releases, requests/[id] (TicketSkeleton), runs/[id], tickets/[id], settings/{api-key,audit,bauherren,connections,health,models,products/new,profile,workspace}. No skeleton: `/`, `/requests`, `/requests/new`, `/settings/products`, `/settings/products/[id]`(+connect), retro pages.

(shell)/layout.tsx data (every page): `currentPersonWorkspace`; if bauherr with ws: `waitingOnOwner(payload,ws)` (sidebar badge count) and `noAgentConnected(payload,{workspace,now})` (`holds`); `cookies().get(SIDEBAR_COOKIE)!=='false'` -> sidebar open; props `email`, `admin`, `productOwner`, `workspaces` ([] for PO), `current` slug, `version=appVersion()`. Passes `logout`, `selectWorkspace` actions into AppShell.

### 2.2 Server-action inventory (69 actions + 1 query)

Transport today: Next server actions (POST to the page URL with `Next-Action` id; args serialized by React Flight). Two calling styles: (A) typed call returning a result object; (B) `useActionState`/`<form action>` with `(prev: FormState, fd: FormData)`. All run `currentWorkspace()` (bauherr + selected workspace cookie) unless noted. "404" = `notFound()` thrown (the client sees an error boundary). Port: `POST /api/...` JSON; auth = session cookie; workspace from `bauherr-ws` cookie (or explicit header) exactly as `currentWorkspace`; 404 -> HTTP 404, domain errors -> 200 `{error}` or 4xx `{error}` (keep the strings).

`FormState = { saved?: boolean; error?: string; fields?: Record<string,string>; notice?: string }`. `run(fn, rename)`: ok -> `{saved:true, notice: <string returned by fn>||undefined}`; throw -> `{error: message}` or, when error has `.data.errors[]` / is Payload `ValidationError`: `{fields:{[rename[path]??path]:message}, error: "1 field needs attention" | "N fields need attention" | message}`; `NEXT_REDIRECT` digest is re-thrown (so a redirect inside `run` still redirects). `act(rename, fn)` = ctx + `run` + `revalidatePath('/settings','layout')` when `saved`. `only(user)` throws `"Only an Admin can change this."` unless role admin.

Common guards:
- `allowed(recordId)` in inbox/steer: person from `currentWorkspace`; `requestScope(payload,recordId).workspace===workspace.id` and `mayDecide(person,ws)` else 404.
- `allowed(id)` in tickets/run-actions: `readRecord(payload,id)` (RecordNotFound -> null) `.workspace===ws` and `mayDecide` else 404.
- `person = {id:String(user.id), role, workspaceIds:[ws.id], name:personOf(user)}`.

#### Board / inbox / conversations
| Action | File | Args | Calls | Returns / effects |
|---|---|---|---|---|
| `moveCard(recordId, afterId\|null)` | (shell)/actions.ts | ints>0 (zod) | `moveInStage` (lib/reorder: `loadRows`, same-stage non-parked non-done, `rankChanges`, DB tx `setRank` for each change) | `{moved:boolean}`; bad input/no ws -> 404; no revalidate |
| `moreCards(req)` | (shell)/lane-actions.tsx | `{stage (not done), show, product?, relation?, parent? ('with'\|'without'), limit (1..1000, default 30), cursor:{rank,enteredAt ISO,id}}` | `laneMore`, `blockingFirst`, `itemOf` (React node!) | `{items:Item<ReactNode>[], cursor: LaneCursor\|null}`; cursor = `laneCursor(last)` only if `cards.length===limit`. RETURNS JSX: port must return data and render in SPA |
| `moreInbox(cursor, limit=50)` | inbox/actions.ts | `cursor:{updatedAt ISO,id,blocked:boolean}`, limit 1..1000 | `inboxMore(group:'you', after, limit)` | `{rows:InboxRow[], cursor|null}` (cursor null unless `rows.length===limit`) |
| `steerTicket({recordId,text})` | inbox/steer.ts | text trim 1..`MESSAGE_TEXT_MAX` | `allowed`; `steerModel(payload)` (fake if `BAUHERR_E2E_FAKE_FORGE=1`); `steerTurn(payload,{model},{workspace,recordId,text})` | `{outcome: SteerOutcome}`; `RecordNotFound` -> 404; model errors propagate (throw) |
| `noteUndone(recordId)` | inbox/steer.ts | int>0 | `allowed`; `steerConversation(payload,ws,id)`; `appendMessage(...role:'assistant', text:UNDONE_NOTE, fileIds:[])` | void |
| (client-only) `lib/inbox-send.sendComment(recordId,text)` | lib/inbox-send.ts | | `startRequestConversation` then `commentOnRequestAction({recordId,conversationId,text,fileIds:[]})` | `string\|null` error |

#### Requests (PO + bauherr)
| Action | File | Args | Calls | Returns / effects |
|---|---|---|---|---|
| `startRequestConversation(recordId)` | requests/actions.ts | int>0 (zod `.parse` throws) | `allowed` (`requirePerson`, `requestScope`, `mayOpenRequest` else 404); `requestConversation(payload,ws,recordId)` | conversation id (number) |
| `commentOnRequestAction(raw)` | same | `{recordId, conversationId, text<=MESSAGE_TEXT_MAX, fileIds<=MESSAGE_FILES_MAX}` | `allowed`; `commentOnRequest({payload, forge: engineDeps(payload).forge, origin: publicUrl(), key: secret('PAYLOAD_SECRET')}, {..., author:personOf, role: PO?'product-owner':'bauherr', actorId})` | `{error?}`; invalid input -> `{error:'Write a comment or attach a file.'}`; `UploadRefused`/`CommentRefused` -> `{error:message}`; revalidate `/requests/{id}`, `/tickets/{id}` |
| `chooseRequestProduct(product)` | same | int>0 | `readableProducts` must include id else 404 | sets cookie `bauherr-request-product=<id>` (path `/`, lax, maxAge 31536000); `redirect('/requests?product=<id>')` |
| `moreRequests(req)` | requests/more-actions.tsx | `{product, show: REQUEST_FILTERS, limit?(1..1000), cursor:{changedAt ISO,id}}` | `requireRequestsReader`, `readableProducts`, `requestChunk` | `{rows: ReactNode[] (RequestRow), cursor}` RETURNS JSX |

#### Tickets (bauherr, `mayDecide`)
| Action | File | Args | Calls | Returns / effects |
|---|---|---|---|---|
| `decideTicket(raw)` | tickets/actions.ts | `{recordId, ask, choice, seq>=0, note?, answers?:Record<string,string>, ownAnswers?:Record, dropRelations?:int[], criteria?:string[]}` | `decide(recordId, person, Decision, engineDeps(payload))` | `{error?}`; `StaleDecision` -> `{error: STALE_SENTENCE}`; `DecisionError` -> message; `RecordNotFound`/invalid/no ws -> 404; other throws; revalidate `/tickets/{id}`. Called by: DecisionForm, BackToBrief, inbox use-ticket-decisions, retro OutcomeTickets/RetroOutcome |
| `archiveTicket`/`discardTicket`/`restoreTicket(raw)` | tickets/archive-actions.ts | `{recordId, reason? trim 1..NOTE_MAX}` | `archive`/`discard`/`restore(recordId, person, engineDeps, reason)` | `{error?}`; `DecisionError` -> message; `RecordNotFound` -> 404; revalidate `/tickets/{id}`, `/inbox` |
| `answerBriefQuestion(raw)` | tickets/refine-actions.ts | `answerInput` (core/refine/answer) | `answerDecision` -> `RefineFrom`, then `turnFor` | `RefineResult {error?, failed?}` |
| `commentOnMockup(raw)` | same | `pinInput` | `pinFrom` -> turnFor | same |
| `retryRefinement(raw)` | same | `{recordId, failedId}` | `retryFrom` -> turnFor | same |
| (internal) `turnFor` | same | | `refineTurn(payload, refineDeps(payload), {workspace,recordId,from})`; `outcome.kind==='failed'` -> `{failed:true}`; `outcome.status==='rewrite'` -> `decide(recordId, person, {ask:'brief', choice:'request-changes', seq: card?.seq??0, note:'The owner answered in a way that changes the ticket: '+note})`; else `mirrorRefined(engineDeps, recordId)` | revalidate `/tickets/{id}` after success; `DecisionError` -> `{error}`; `RecordNotFound` -> 404 |
| `addTicketRelation`/`removeTicketRelation(raw)` | tickets/relation-actions.ts | `{recordId, group (RELATION_GROUPS), other}` | `mayDecide`; `itemOfRecord`; edge: group `blocked-by` => `{from:other,to:mine,type:'blocks'}` else `{from:mine,to:other,type:group}` with group in `part-of\|blocks\|relates-to`; keeper = forge side per `typeOf(type).forge.ticketIs` else mine; `recordOfItem(keeper)`; `createWriter(payload).addRelation\|removeRelation(keeperRecord, edge)` | `{error?}`: keeper not on board -> `'That ticket is not on the board, so the link cannot be written to the forge.'`; `RelationRefused`/`WriteError` -> message; revalidate `/tickets/{id}` |
| `searchRelationCandidates({recordId,query<=200})` | same | | `mayDecide`; `searchTickets(payload,ws,recordId,query)` | `Candidate[]` |
| `steerRun({recordId,text})` | tickets/run-actions.ts | text trim 1..MESSAGE_TEXT_MAX | `allowed`; `requestConversation`; `commentOnRequest(... role:'bauherr', fileIds:[], author:person.name)` | `{error?}` (`CommentRefused`); revalidate `/tickets/{id}` |
| `stopTicketRun(recordId)` / `restartTicketRun(recordId)` | same | int>0 | `allowed`; `stopRun` / `restartRun(id, person, engineDeps)` | `{error?}` (`NothingToStop`, `DecisionError`); revalidate `/tickets/{id}` (+ `/` for restart) |

#### Retro / memory
| Action | File | Args | Calls | Returns / effects |
|---|---|---|---|---|
| `saveDocumentAction(raw)` | memory/document-actions.ts | `{scope: DOCUMENT_SCOPES (factory\|workspace\|product), product?, body}` | `currentWorkspace`; target: factory `{scope}`, workspace `{scope,workspace}`, product needs `product` else `{error:'Pick a document to save.'}`; `saveDocument(payload, who, target, body)` | `{error?}`; `MemoryNotFound` -> 404; `MemoryError` -> message; revalidate `/memory` |
| `startRetroAction(FormData)` | memory/retro/actions.ts | fields `product,range,tag,from,to,since` | `held()`; `rangeFromParams`; `startRetro(payload, converseDeps, who, {product,...range})` | always redirect: invalid -> `/memory/retro`; error -> `/memory/retro?<fields>&error=<msg>`; ok -> `/memory/retro/{id}` |
| `prepareOpeningAction(retro)` | same | | `prepareOpening(...)` | `{error?}` (`failure()`), revalidate `/memory/retro/{id}` |
| `sendMessageAction(retro,text)` | same | | `sendMessage(...)` | `{error?}`, revalidate retro page |
| `acceptProposalAction(retro,id:string)` | same | | `acceptProposal(payload,who,retro,id)` | `{error?}`, revalidate retro page |
| `toOutcomeAction(retro)` | same | | `buildOutcome(payload,who,retro)` | redirect `/memory/retro/{id}/outcome` (also used as `<form action>`) |
| `decideChangeAction(retro,id,value)` / `decideTicketAction` | same | value parsed by `z.enum(DECISIONS)` (`.parse` throws on bad) | `decideChange` / `decideTicket` (core/retro/outcome-edit) | `{outcome?:Outcome, error?}` |
| `editChangeAction(retro,id,add)` | same | | `editChange` | `{outcome?, error?}` |
| `applyRetroAction(retro)` | same | | `applyRetro(payload, {writer:createWriter, factoryRepo()}, who, retro)` | `{outcome?,error?}`; revalidate `/memory` |
| `failure(error)` | lib/retro-wiring.ts | | `RetroNotFound` -> 404; `RetroError|MemoryError|WriteError|ModelUnavailable` -> `{error:message}`; else rethrow | |

#### Releases (all take `FormData`, return void; every one starts with `inProduct(form)`)
`inProduct`: `held()`; `product` coerced int>0 else 404; `releasesPage(payload,{workspace,product})` must return `product.id===product` else 404; `at={workspace,product,version:UNRELEASED}`.
| Action | Fields | Calls | Effects |
|---|---|---|---|
| `writeNotesAction` | product | `writeNotesFor(payload, at, view.ready?.tickets??[], llm)` with `gatewayModel(payload)(workspace, system, [{role:'user',content}])` | revalidate `/releases` |
| `editNoteAction` | product,item,title,text,area | `editItem` | revalidate |
| `addNoteAction` | product,kind (`new`\|`fixed`; invalid = silently skipped),title,text,area | `addItem(payload,at,kind,edit,ticketNumbers)` | revalidate |
| `removeNoteAction` | product,item | `removeItem` | revalidate |
| `releaseAction` | product,version(trim) | `createReleaser(payload).start({workspace,product,version,notesLink:`${publicUrl()}/releases?product=${product}#notes`}, llm)` | `ReleaseRefused` -> `redirect('/releases?product=<id>&refused=<urlencoded msg>')`; else revalidate |
| `answerReleaseAction` | product,run (int>0),option (`OPTIONS` from core/releases/run-steps) | `createReleaser(payload).answer(at,run,option)`; silently ignores invalid ints/options | revalidate |

#### Auth / workspace (lib/actions.ts)
| Action | Args | Calls | Effects |
|---|---|---|---|
| `login(FormData)` | email,password | `signInWithPassword(payload,email,password,clientIp(headers()))` (src/lib/login-lock); `LoginBusy` or status 401 swallowed | no token -> `redirect('/login?error=1')`; else Payload cookie via `generatePayloadCookie` set (httpOnly, path `/`, lax, `secure` from cookie, expires) then `redirect('/')`. other errors rethrown |
| `logout()` | | `payload.auth`; `bauherren.sessionVersion += 1` (invalidates OIDC session JWT); `logoutOperation`; delete cookies `${cookiePrefix}-token` and `SESSION_COOKIE` | `redirect('/login')` |
| `selectWorkspace(slug)` | slug | `requireBauherr` + membership in `workspacesOf` | sets cookie `bauherr-ws=<slug>` (path `/`, lax, maxAge 31536000) only if member; always `redirect('/')` |

#### Settings (form actions `(prev, fd) => FormState`; all `act(...)` unless noted; revalidate `/settings` layout on `saved`)
| Action (file) | fd fields | Behaviour |
|---|---|---|
| `saveGeneral` (settings/actions) | name | admin; `workspaces.update{name}` (overrideAccess false, user) |
| `saveModels` | budgetUnit (`tokens` else `usd`), budgetAmount ('' -> null), tier_cheap, tier_standard, tier_strong | admin; rename field errors `budgetUsd30d`,`budgetTokens30d` -> `budgetAmount`; if provider preset has no `defaultModels` all 3 tiers required (`tier_<t>`: "This provider has no default; set a model id"); `modelByTier = {cheap,standard,strong}` each qualified `"<firstLlmSlug>/<id>"` unless it already starts with any llm slug `/`; writes `budgetUnit` + (`budgetUsd30d` or `budgetTokens30d`) |
| `savePathSets` | id, sets | admin; `assertInWorkspace(products)`; `parsePathSets(sets)` error -> field `sets`; update `products.pathSets` |
| `rotateWorkspaceKey` | | admin; `rotateKey(createLocalReq({user}), ws)` (src/lib/gateway) |
| `updatePricesNow` | | admin; `refreshPrices(payload,{force:true})`; error -> its message; `null` -> "Price updates are switched off on this instance (BAUHERR_PRICES_REFRESH=0)." |
| `addRepository` | id (product), connection, fullName, readTickets=`on` | admin; product in ws; `first = no ticket_sources for product`; `repositories.create{fullName,product,workspace}`; if `readTickets=on`: `ticket_sources.create{repo,connection,product,workspace}` + `markConnected(payload,product,now)` (rollback: delete the repository on failure); if first && readTickets -> `redirect('/settings/products/{id}/connect')` |
| `repositoriesOf(connection)` (query, not FormState) | number | admin (`only`); connection in ws; `listRepos` (3000 ms timeout, `backendFor(...).forge.listRepositories()`, sorted fullName) | `string[] | null` (null on any error) |
| `createProductWithRepo` | name, slug (default `slugOf(name)`), connection, fullName (`__other` -> `repoOther`), open (`1`) | admin; slug unique per ws (field `slug`: "Another Product already uses this short name."); fullName required (field `fullName`) and `/^[\w.-]+(?:\/[\w.-]+)+$/`; slug `/^[a-z0-9-]+$/`; creates product then repository+source (readTickets forced `on`); failure deletes product; `open=1` -> redirect connect page |
| `removeDoc` | collection (`products\|repositories\|ticket_sources\|bauherren`), id | admin; bauherren: not self, `assertAnotherAdmin`; others `assertInWorkspace`; product: `blockedBy` + `assertNoTickets`; `deleteSourceMirror`/`deleteProductMirror` first; `payload.delete`; product -> `redirect('/settings/products')` |
| `saveConnection` | id?, kind, name, provider, PRESET_FIELDS*, writesMockups, secret, forge config keys (via `forgeConfig`) | admin; llm-provider: `data.provider`, preset fields if present, `config={writesMockups: '0'|'1'}` if present; forge kinds: `config=forgeConfig(...)`; `secret` only if non-empty; update (id, in ws; if secret changed on forge connection reset `capabilities.verifiedAt/lastError`) or create (`workspace`) |
| `verifyConnection` | id | admin; llm-provider: no-op update; forge: `verifyForge(conn,{maxRetries:0,timeoutMs:10000})`; writes `capabilities.verifiedAt` (ISO or null) + `lastError`; on failure throws `"The forge did not accept <cred>: msg"` (status 401/403) or `"Could not verify <cred>: msg"` |
| `createBauherr` | email, role (`admin\|bauherr`), workspaces[] | admin; every workspace must be in admin's `workspacesOf`; creates account with random 12-byte base64url password; notice `Temporary password (shown once): <pw>`; tenants = `[{tenant}]` |
| `createProductOwner` | email, workspace, scope (`workspace` else `products`), products[] | admin; role `product-owner`, `assignments:[{workspace,scope,products}]`; same temp password notice |
| `saveAssignment` | id, workspace, scope (`none` removes), products[] | admin; target role must be `product-owner`; replaces that workspace's assignment row; under `withLoginLock(email)` |
| `changeRole` | id, role (`bauherr\|product-owner`), from | admin; not self; `target.role===from` else "This account changed meanwhile. Reload the page."; admin target -> `assertAnotherAdmin`; no-op if same; `withLoginLock` |
| `saveBauherr` (needs `githubKnows`) | id, role, workspaces[], githubLogin, oidcSubject | admin; rules: not PO ("Use the Product owner form."), role admin\|bauherr, cannot change own role, demoting an admin or an admin dropping own last workspace needs `assertAnotherAdmin`; githubLogin (`@` stripped) validated against first github connection `userExists` (10 s, fails open) -> field error `githubLogin`; writes role, tenants, githubLogin, oidcSubject (null if empty); `withLoginLock` |
| `unlockBauherr` | id | admin; sets `lockUntil:null, loginAttempts:0` under `withLoginLock` |
| `createWorkspace` | name, slug | admin; slug `slugOf(slug||name)`; creates workspace and appends tenant to the creator's `tenants` |
| `deleteWorkspace` | confirm | admin; `confirm===workspace.name` else "Type the Workspace name to confirm."; `archiveWorkspace(payload,user,ws)` (soft delete, `RESTORE_DAYS`) |
| `restoreWorkspaceAction` | id | admin; `restoreWorkspace` |
| `mintOwnAgentKey` | label | any bauherr; `mintAgentKey(payload,user,label,wsId)`; returned string = notice (key shown once) |
| `revokeOwnAgentKey` | id | `revokeAgentKey(payload,user,id)` |
| `rotateOwnKey` / `revokeOwnKey` | | `rotateApiKey` / `revokeApiKey` (personal, human key; notice = key) |
| `saveOwnLogin` (profile/actions) | githubLogin | any bauherr; `@` stripped; `bauherren.update{githubLogin: login||null}` under `withLoginLock(email)`, `overrideAccess:false`; revalidate `/settings` layout |
| `setProductState` (settings/state-action) | id, state (`observing\|active`) | admin; product in ws; update `products.state`; transition `!=active -> active` calls `sendDeferred(engineDeps, id)` (replays deferred events) |
| `createWebhookSecret` (webhook-action) | id (connection) | admin; connection in ws, kind != llm-provider ("Only forge Connections have a webhook."); `webhookSecret = randomBytes(32).hex`; returns secret as notice |
| `saveExecutor` / `saveReleaseMode` / `saveIntake` / `saveGates` / `saveProof` / `copyForgeChecks` (products/[id]/actions) | id + section fields | admin; `save()`: product via `productSettings` ("Not in this Workspace"), builds data, `products.update(overrideAccess:false)`. Fields/validation in 3 |
| `saveReadinessFix` | id, check | `proposedChange`+`settingData` then `save` |
| `checkReadinessNow` | id | admin; `refreshReadiness(payload, defaultDeps, filter)`; errors -> "Could not read the repository: a; b"; revalidates `/settings` layout and `/releases` |
| `makeReadinessTicket` | id, check | `openReadinessTicket(payload,{person,workspace},{product,check,now}, createWriter)` (no `only`: bauherr + `mayDecide` inside core) |
| `saveAlerts` / `createAlertSecret` (products/[id]/alerts) | id, incidentIntake=`on` / none | admin; `products.update{incidentIntake}` / `{incidentSecret: randomBytes(32).hex}` and secret returned as notice |

### 2.3 Exported helpers other areas use (outside this dir)
- `lib/session.ts`: `getPerson`, `requirePerson`, `requireBauherr`, `currentWorkspace`, `currentPersonWorkspace`, `workspacesOf`, `payloadClient`, `WS_COOKIE`, types `Person`, `Bauherr`, `Workspace`. Used by `src/app/api/*` and `src/app/mcp` via `lib/conversation-access.ts` (`grantWorkspace`, `grantConversation(rawId,'files'|'all')`, `grantNewRequest`, `grantRequest`, each returns `Granted|Response(401|404)`) and `lib/unauthorized.ts` (`401 {error:'Sign in first.'}`).
- `lib/request-wiring.ts` (`turnDeps`, `sendDeps`, `refusal`: `RequestError` -> 400, `ModelUnavailable|WriteError` -> 502) used by `api/requests/[id]/route.ts`.
- `lib/change-tables.ts` `CHANGE_TABLES` used by `api/changes/route.ts`; AutoRefresh polls `/api/changes?tables=a,b` every 5000 ms, expects `{v:number}`, pauses within `QUIET_MS=1500` of pointerdown/keydown or while `[aria-busy="true"]`, refreshes only when visible.
- `lib/retro-model.ts` `gatewayModel(payload)`: POST `${GATEWAY_URL}/v1/messages` `{model: tierModels(...).standard, max_tokens: 4000, system, messages}`, bearer = `decrypt(workspace.gatewayKey)`, timeout 120000 ms; errors `ModelNotConnected` ("The model gateway is not set up: connect a model provider first." / "This Workspace has no gateway key yet."), `ModelUnavailable("The model did not answer (HTTP n). Try again.")`; returns first `text` content part.
- Pure helper modules consumed by `components/` and tests: see 1 list; signatures stay in TS unless Rust needs them (server-computed view models: `inbox-thread.threadOf`, `inbox-decision.decisionOf`, `inbox-brief.briefOf`, `ticket-result.resultModelOf`, `factory.*`, `stage.*`, `requests.requestChunk`). Decision for designer: compute in Rust and send JSON, or send raw core views and keep these in the SPA (they are pure TS over `TicketView`).

## 3. State machines and invariants

- Workspace selection: cookie `bauherr-ws`=slug; resolved = membership match else first (name-sorted) else null. Cookie only written when slug is a member (`selectWorkspace`). maxAge 31536000.
- Login: password (Payload auth cookie `${cookiePrefix}-token`) OR OIDC (`SESSION_COOKIE` signed JWT-like `signSession(id, sessionVersion)`; `logout` and `signInAccount` refusal bump `sessionVersion` which kills outstanding sessions). Errors: `/login?error=1` password; `oidc-link` (resolveAccount action `refuse`: email already has a non-linked account), `oidc-role` (`roleRequired()` and claims give no role), `oidc` generic.
- `signInAccount` (account.ts): claims `email` lowercased; `subject = "${iss}|${sub}"`; lookup by `oidcSubject`, else by email only if no subject match; `resolveAccount` -> `refuse` | link/create; `syncFrom(claims)` -> `{role?, slugs?}`; role required & absent -> bump sessionVersion of subject account, log `oidc_login_refused`, `{refused:'oidc-role'}`; tenants from `slugs` (`undefined` = leave; `[]` = clear; else workspaces where `slug in`); data `{role: resyncRole(existing.role, sync.role), tenants, oidcSubject, oidcSynced: now ISO}`; create adds `email`, random 32-byte hex password, context `{oidc:true}`.
- Connect phase (`connect-phase.ts`): `phaseOf({sources,syncCompleted,active})`: active -> 4; sources==0 -> 1; syncCompleted -> 3 else 2. `stepState(step,phase)`: phase 4 or step<phase -> `done`; step==phase -> `current`; else `waiting`. Phase 2 enables AutoRefresh SOURCE_TABLES.
- Product state: `observing` <-> `active`; entering `active` triggers `sendDeferred` once per transition (only from non-active).
- Stage panel selection (`stage.ts`): `STEPS = STAGES - done` (intake, brief, build, verify, ship); adopted tickets skip intake and build. `currentOf`: stage done or merge-failed -> `ship`, clamped to first step if not in steps (fallback `verify`). `mergeFailed = card.reason==='failed-runs' && last failure stage==='ship'`. `waitingStage`: no waiting tab -> null; mergeFailed -> ship; tab `result` -> verify; card brief -> brief; else current. `selectStage(view,raw)`: raw valid and in steps else default (`waitingStage ?? currentOf`). `showsPanel(stage)`: brief always; intake only if `view.stage==='intake'`; verify if `record.result!==null`; else `waits===stage && stage!=='done'`. `panelTab`: result iff (stage verify or ship+mergeFailed) and `record.result!==null`, else brief. `stageHref(id,stage)` = `/tickets/{id}` or `?stage=`.
- `waitingTab` (`ticket.ts`): no card -> null; card kind not `question` -> that kind (`brief|result`); question -> `result` if ticket stage in verify/ship/done and `record.result!==null`, else `brief`.
- Factory board: `whoOf`: stage done -> null; state stuck -> `stuck`; owner -> `you`; agents -> `working`; else `others`. `isDimmed(show,who)`: show!=all && who!=show && !(show==='you' && who==='stuck'). `countShows`: `all/others` start at parked+held; per non-done stage: all += owner+agents+stuck+others; you += owner+stuck; working += agents; stuck; others. `workerOf(leasedBy)`: prefix `runner-` -> mark R "Runner"; else S "Session <first 8>". `blockingFirst` stable-sorts blocking cards first. `scopeOf`: relation filter; `group=parent` => lane scope `parent:'without'` and a second board `parent:'with'`.
- Insights params: `days` must be 7|30|90 else 30; product int>0 else undefined.
- Request list: `REQUEST_PAGE=50`; `moreOf` only when chunk cursor non-null with `left = counts[filter] - list.length`; totals `open+live+closed`; `total===0` -> FirstVisit, hide filters/button.
- Inbox: `INBOX_PAGE=50`; `pagingOf`: cursor kept only if `cards.length>=50`; `moreInbox` cursor only if `rows.length===limit`. `waitsOf`: noSession -> Session; brief -> Brief; result -> Result; reason failed-runs -> Failed; else Question. `mergeRows` de-dupes by id keeping first. `neighbour` clamps, no wrap.
- Inbox decision model (`inbox-decision.ts`): `askOf(card)` = `question:<reason>` or card kind. Options sorted by tier primary < secondary < ghost; primary = `send-back/request-changes` if brief with missing answers, else for questions `recommended` then `PRIMARY_CHOICE[key]`, others `PRIMARY_CHOICE` then recommended, else first option. Ghost choices `discard, close, not-a-bug`. Note spec: `drop-criteria` -> optional note; `NOTE_PROMPTS[ask/choice]` -> required note. `decisionOf.key = "<recordId>:<ask>:<seq>"` (idempotency/staleness key; server checks `seq`). Missing answers (`inbox-missing.ts`): failed refine turns -> headline and send-back note (`NOTE_MAX` cut). Constants: `UNDO_MS=6000`, `DECIDED_LIMIT=8`.
- Decision staleness: `decide()` compares `seq` vs card seq; mismatch -> `StaleDecision` -> `STALE_SENTENCE` "The ticket moved while this was open. Reload to see where it is now."
- Refine rewrite: when a refine turn ends `status==='rewrite'` the server issues a synthetic `request-changes` decision on `ask:'brief'` with note prefix `The owner answered in a way that changes the ticket: `.
- Memory: `DOCUMENT_MAX_LINES` limit; line rules (`memory-checks.ts`): headings must be `## <SECTIONS>` (fixed), `#NNN` ticket numbers forbidden, fenced code skipped; `lineCount` = split on `\n` ignoring a trailing newline, empty = 0. Authority: factory doc -> admin; workspace/product -> `mayDecide`.
- Retro range (`retro-range.ts`): `range=tag&tag=X` -> since tag; `range=dates` needs both `YYYY-MM-DD`, `from<to`; else `since` (date) else now-30d; labels "Since X", "<d> to <d>", "Since the last Retro", "Last 30 days (no earlier Retro)". Start page tags: release-like `/^v?\d+\.\d+\.\d+/`, newest 6.
- Settings product sections (`product-sections.ts`): `whole(min,max)` = digits only trimmed, message "Enter a whole number from {min} to {max}."; intake: `outsideIssuesPerDay` 1..50, `reporterRemindDays` 1..90, `reporterSilentDays` 1..90 and must be `> remind` ("Silence counts after the reminder: use more days." on `reporterSilentDays`), `excludedLabels` comma list (each <=100), `autoClose` checkbox `on` -> stored as `intakeExcludedLabels`; (NOTE `autoClose` is parsed but `saveIntake` drops it: `{excludedLabels,...rest}` spreads `autoClose` into data); proof: `requiredChecks`,`deployChecks` comma lists (each <=100, stored joined `", "`), `deployWaitMinutes` 5..1440, `stagingUrl` empty or http(s); gates: `backlogBriefLimit` 1..50, `autoAcceptMaxSendBack` 0..100, `riskAreas[]` must be keys of `product.pathSets`, `autoAccept` checkbox; `executor` `session|runner` ("Choose a session or the Runner."), `releaseMode` `factory|direct` ("Choose how releases happen."). Errors surface as `{path,message}` -> `FormState.fields`.
- `copyForgeChecks`: only if `product.requiredChecks.trim()===''` ("Required checks are already set.") and forge reports >=1 required check ("The forge does not require any checks.").
- Gateway status (`gateway-setup.ts`): `on = !!GATEWAY_ADMIN_URL`; `up = health.up && now - checkedAt < 5 min`; message when unchecked "The gateway has not been checked yet; the first check runs within a minute."; off message "The gateway is off on this instance (GATEWAY_ADMIN_URL is not set)."
- Health page (`health/page.tsx`): budget badge: gateway off -> "Gateway off"; no spend -> "Unavailable"; no limit -> "No limit"; spent>=limit "Exhausted"; spent>=0.8*limit "Near limit"; else "OK". Forge budget string `"<remaining> of <limit> calls left"` / "not measured yet", ` · polling slowed` if `isLowBudget`, ` · paused until HH:MM UTC (<reason>)` if `pausedUntil>now`. Jobs window: last 24 h for queued/running/failed; oldest queued looks 7 d back.
- Version string (`version.ts`): `BAUHERR_VERSION` set and != dev -> `v<ver> · <build date>`; else `dev · <build ts> UTC · <rev7>` ; else `dev+<rev7>` ; else `dev`. Build ts = `BAUHERR_BUILD_DATE` else mtime of `.next/BUILD_ID` (production only).
- `status-words`/`request-words`/`ticket-words`/`inbox-words`: user-facing strings keyed by `TicketStatus`, `BriefReason|QuestionReason`, choices; they are the copy source of truth and tests pin them (`ticket-words.test.ts`, `factory-lib.test.ts`). Port verbatim.
- Idempotency/ordering: none of the actions carry idempotency keys; `decideTicket` relies on `seq`; `moveCard` recomputes ranks inside one DB transaction; `createProductWithRepo` and `addRepository` compensate (delete product/repository) on partial failure; `createWorkspace` is two writes without a transaction (workspace, then tenant link; orphan possible).

## 4. Persisted data touched (Payload collection -> table; fields as used here)

| Collection | Fields read/written here |
|---|---|
| `bauherren` (accounts) | `email`, `role` (`admin\|bauherr\|product-owner`), `tenants[].tenant`->workspaces, `assignments[{workspace,scope:'workspace'\|'products',products[]}]`, `githubLogin`, `oidcSubject`, `oidcSynced`, `sessionVersion`, `lockUntil`, `loginAttempts`, `password` (hash; temp passwords), `uiPrefs`(not here) |
| `workspaces` | `name`, `slug`, `budgetUnit` (`usd\|tokens`), `budgetUsd30d`, `budgetTokens30d`, `modelByTier{cheap,standard,strong}`, `gatewayKey` (encrypted, never selected into UI), archived flag via `live` where (src/lib/workspace-delete), `knowledgeRepo`, `knowledgeConnection` |
| `products` | `name`, `slug`, `workspace`, `state`, `stagingUrl`, `pathSets`, `requiredChecks`, `deployChecks`, `deployWaitMinutes`, `executor`, `releaseMode`, `intakeExcludedLabels`, `outsideIssuesPerDay`, `reporterRemindDays`, `reporterSilentDays`, `autoClose`, `backlogBriefLimit`, `autoAcceptMaxSendBack`, `autoAccept`, `riskAreas`, `incidentIntake`, `incidentSecret` |
| `repositories` | `fullName`, `product`, `workspace` |
| `ticket_sources` | `repo`, `connection`, `product`, `workspace`, `cursor`, `lastPolledAt`, `lastError`, `updatedAt` |
| `connections` | `workspace`, `name`, `kind` (`github\|gitlab\|llm-provider`), `provider`, preset fields, `config{baseUrl,appId,installationId,awsRegion,vertexProject,vertexRegion,azureResource,writesMockups}`, `secret` (write-only, excluded via `select:{secret:false}`), `slug`, `capabilities{verifiedAt,lastError,...}`, `forgeLimits{limit,remaining,pausedUntil,pauseReason}`, raw SQL: `webhook_secret` (only `IS NOT NULL` exposed), `webhook_delivered_at` |
| `human_touches` | `workspace`, `actor`, `kind`, `at`, `createdAt` (audit view) |
| `payload-jobs` | `createdAt`, `completedAt`, `processing`, `hasError` (health counts) |
| `instance_state` | key `'gateway'` -> `GatewayHealth {up,message,checkedAt}` |
| `request_drafts` | raw SQL `record_id`, `created_by` (email) -> `sentRecordIdsOf` |
| `records`, `events`, `stage_runs`, `mirror_items`, `mirror_checks`, `agent_sessions`, conversations/messages, retros/retro_messages, release_notes/product_releases, `memory_document_versions`, `repo_instruction_files`, `agent_keys`, `attachments` | touched only through `core/*` views/stores (other specs); raw SQL in `lib/reorder` (`setRank` via drizzle tx) |

Raw SQL in this scope (must be re-written in sqlx): `git-connections.ts` (`connections` github/gitlab by workspace), `webhook.ts` (webhook flags), `requests.ts` (`request_drafts`), `reorder.ts` transaction. Everything else is Payload `find/findByID/create/update/delete/count` with `overrideAccess` toggles (`false` = Payload collection access rules run as the user; `true` = system).

## 5. Config

Env read in this scope: `GATEWAY_UI_URL` (insights link; http/https only), `GATEWAY_URL` (LLM base), `GATEWAY_ADMIN_URL` (gateway on/off, gateway health), `GATEWAY_DATABASE_URL` (+`gatewayEnabled()`: budget spend via `budgetStatus(slug)`), `BAUHERR_E2E_FAKE_FORGE=1` (fake models; `assertFakeAllowed` guards against prod), `BAUHERR_VERSION`, `BAUHERR_BUILD_DATE`, `BAUHERR_REVISION`, `NODE_ENV`, `PAYLOAD_SECRET` (via `secret()`: request-file HMAC key), `BAUHERR_PRICES_REFRESH` (0 disables price refresh). Via helpers: OIDC settings in `src/lib/oidc` (`oidcEnabled`, `oidcDisplayName`, `publicUrl`, `roleRequired`, `warnIfMisconfigured`), `OIDC_COOKIE`, `SESSION_COOKIE`, `SESSION_TTL_S` in `src/lib/oidc-session`, `factoryRepo()` (`lib/retro-settings`).

Constants: cookies `bauherr-ws`, `bauherr-request-product`, `SIDEBAR_COOKIE` (components/ui/sidebar-cookie; value `'false'` = collapsed), localStorage `bauherr-theme`; limits `MAX_WINDOW=1000`, `REQUEST_PAGE=50`, `INBOX_PAGE=50`, `LANE_PAGE=30`, `MESSAGE_TEXT_MAX`, `MESSAGE_FILES_MAX` (core/conversations/limits), `NOTE_MAX` (core/limits), `REPO_LIST_MS=3000`, gateway model `MAX_TOKENS=4000`, `TIMEOUT_MS=120000`, forge verify/githubKnows `timeoutMs 10000, maxRetries 0`, AutoRefresh 5000/1500 ms.

## 6. Coupling to Payload / Next.js / Node; other areas

next/* use in scope (files; call counts via grep):
| API | Files | Calls |
|---|---|---|
| `next/navigation` | 33 | `notFound()` ~56 (incl. 2 in layout guards, 5 in each steer/refine/relation/run action file), `redirect()` 22 (login/logout/selectWorkspace, requireperson, `/` PO redirect, runs/[id], settings -> profile, request product, retro start/outcome, releases refused, product create/remove/addRepository) |
| `next/cache` | 15 | `revalidatePath` 31 calls: `/settings` layout x9, `/releases` x8, `/tickets/{id}` x9, `/memory` x2, `/memory/retro/{id}` x3, `/requests/{id}` x1, `/inbox` x1, `/` x1. Port: no server cache; SPA invalidates its queries |
| `next/headers` | 6 | `cookies()` 9 (read `bauherr-ws`, `bauherr-request-product`, sidebar; set `bauherr-ws`, `bauherr-request-product`, Payload token; delete token + session), `headers()` 3 (`payload.auth`, `clientIp`) |
| `next/link` | 7 | `<Link>` 12 (memory, retro, connect, products, requests) -> SPA router link |
| `next/server` | 2 | `NextResponse.redirect` + cookie set/delete in OIDC routes (9 cookie ops), `NextRequest` |
| `next/font/local`, `Metadata` | 1 | root layout fonts/title |
| `next/image` | 0 | |
| `next/dynamic`, `next/script` | 0 | |
| `useRouter/usePathname/useSearchParams` in scope | 0 (22 files in `components/`, 19 `router.*` calls: owned by the components spec) | |
| React 19 server features | | `react.cache` x3 (`getPerson`, `workspacesOf`, `ticketRefs`), `export const dynamic='force-dynamic'` x28 pages + root, `<Suspense>` x3 (Factory page streaming), async `params`/`searchParams` Promises everywhere, `'use server'` in 21 files, server actions returning JSX (`moreCards`, `moreRequests`), `bind(null, id)` of actions passed to client components (retro outcome), `<form action={serverAction}>` (login, `toOutcomeAction`), `useActionState` (6 uses in components) |

Payload coupling (replace with sqlx + own auth): `payloadClient()`/`getPayload({config})`, `payload.auth({headers})` (cookie JWT, session lock `withLoginLock`, `loginAttempts/lockUntil`), `generatePayloadCookie`, `logoutOperation`, `createLocalReq`, `ValidationError` (field errors), `payload.find/findByID/create/update/delete/count` with `where` DSL, collection access rules via `overrideAccess:false`, `payload.db.drizzle` raw SQL, `payload.logger`, `@payload-config`, `TypedUser`, Payload hooks run on create/update (e.g. `context:{oidc:true}`; account hooks not visible here: hashing, session version). Admin UI `(payload)` route is out of scope.

Other-area coupling (callers/callees): core views (`core/views/*`: board, lanes, inbox, ticket, request-*, run, insights-page, holds, owner, capacity, stats, someday, product-settings, first-look, memory-products, instruction-files, refs, ticket-relations, run-feed, rows, reorder), `core/decide`, `core/archive`, `core/stop`, `core/refine/*`, `core/retro/*`, `core/releases/*`, `core/requests/*`, `core/steer/*`, `core/memory(-documents)`, `core/readiness/*`, `core/mirror/*`, `core/forge/{writer,reader,limits,errors}`, `core/conversations/*`, `core/alerts`, `core/deferred`, `core/intake/connected`, `jobs/engine-deps`, `lean` (`requestSkill`, `retroSkill`), `src/lib/{people,person,oidc,oidc-session,login-lock,api-key,gateway,prices,providers,connection,adapters,secrets,settings-guards,workspace-delete,path-sets,fake-guard,retro-settings}`. Callers into this dir: `src/app/api/{requests,conversations,changes}/**` and `src/app/mcp/route.ts` (use `lib/conversation-access`, `lib/session`, `lib/unauthorized`, `lib/request-wiring`, `lib/change-tables`), `components/**` (all actions + lib helpers), tests.

SPA/API contract implication: all `searchParams` listed in 2.1 become SPA query params (same names); 401 for API vs `redirect('/login')` for pages; 404 vs EmptyState distinctions in 2.1 are behaviour the SPA must reproduce.

## 7. Reduce candidates

| Candidate | Evidence | Conf. |
|---|---|---|
| `lib/requests.ts#productsOf`, `OwnedProduct` | only caller is `tests/product-owner-guard-pages.test.ts:79`; `core/views/insights-page` / `core/releases/view` define own `productsOf` | high |
| `lib/requests.ts#requireProductOwner` | no references anywhere (grep) | high |
| `lib/factory.ts#workersOf`, `Worker`, `workerOn` | no callers besides definition (tests use `workerOf` only) | high |
| `lib/format.ts#kilobytes` | no references | high |
| `lib/ticket.ts#RUN_WORDS` | no references | high |
| `lib/question-facts.ts#recommendedOption` | no references (only `questionFacts` used) | high |
| `lib/gateway-setup.ts#loadGatewayHealth` export | only used inside file; `GatewayHealth` read | low (inline) |
| `inbox/page.tsx` `isProductOwner(user)` branch | layout `BauherrOnly` already 404s PO before the page runs | high |
| `(shell)/page.tsx` PO redirect vs. layout | needed (layout is `currentPersonWorkspace`), keep | n/a |
| `lib/settings.ts` re-exports (`loadAudit`, `loadHealth`, `loadBauherren`, `isAdmin`, `only`) | indirection only; pages import both `settings` and `settings-admin` | medium |
| `isAdmin` check inside AdminOnly pages (`audit`, `connections`, `health`, `models`: `if (!isAdmin(user)) notFound()`) | duplicate of layout `AdminOnly` | high |
| `components/LegacyAnchors` + `settings/workspace/page.tsx` | redirects old hashes `#tiers`, `#health` to new pages; comment-free legacy compat | medium |
| `fake-*-model.ts` (4 files, ~200 lines), `refine-model/request-model/steer-model/retro-model` fake switch | e2e only (`BAUHERR_E2E_FAKE_FORGE`); in Rust replace by one test-time `Model` trait impl, not env switch in prod binary | medium |
| `settings/page.tsx` redirect + `requireBauherr` | trivial; becomes a client route redirect | low |
| `settings/products/[id]/actions.ts` `saveIntake`: parsed `autoClose` is spread into the product update unchanged while `excludedLabels` is renamed to `intakeExcludedLabels` (and `parseIntake` returns `autoClose` key) | verify field `autoClose` exists on `products`; otherwise dead/invalid write | medium (check product schema) |
| `lib/fake-guard`, `assertFakeAllowed` x4 modules each calling it at import | duplicate guard registration | low |
| Four near-identical `change()` wrappers (archive/relation/run/refine actions) | same pattern: parse -> person -> try domain -> revalidate; one Rust extractor + error mapper replaces all | high (design) |
| `act()`/`run()`/`FormState` stack | exists only to marry Payload `ValidationError`, `FormData` and `useActionState`; JSON API needs `{error, fields}` only | high (design) |
| `lib/actions.ts#login` form post | replace with `POST /api/auth/login` JSON; `logout`, `selectWorkspace` become simple endpoints | n/a |
| `lib/inbox-send.ts` (6 lines) | two chained actions; fold into one `POST /api/requests/:id/comments` that creates the conversation if missing | medium |
| Both `startRequestConversation` + `commentOnRequestAction` | `requestConversation` is get-or-create; client always calls it right before commenting (`RequestComposer`, `inbox-send`) | medium |
| `runs/[id]` page | only a redirect to `/tickets/{id}?stage=`; keep as SPA redirect route or drop if no external link uses it (MCP/runner output may link to it: grep `/runs/` in `src/core`) | low |

## 8. Tests covering this area (keep as checklist)

Guard matrix (`tests/helpers/guard-lists.ts`, partition tests): every page/route/action/collection must be explicitly listed as PO-open or bauherr-only; "list decides every page"; unlisted pages must 404 a PO.
- [ ] `product-owner-guard-pages.test.ts`: PO gets 404 on all bauherr pages; open pages `''` (static empty state, reads no data), `requests`, `requests/new`, `requests/[id]`, `login`; `productsOf` isolation (a1 only; empty assignments -> []).
- [ ] `product-owner-guard-actions.test.ts`: PO may call only login, logout, `startRequestConversation`, `commentOnRequestAction`, `chooseRequestProduct`, `moreRequests`; all other actions reject.
- [ ] `product-owner-guard-routes.test.ts`, `product-owner-guard-collections.test.ts`: API routes and collection access (PO reads only own account; updates only uiPrefs/password/githubLogin).
- [ ] `request-page-guard.test.ts`, `request-new-guard.test.ts`, `requests-bauherr-access.test.ts`: `/requests/[id]` 404 outside assigned product; new-request offers only assigned products; bauherr sees workspace products; `chooseRequestProduct` cookie rule.
- [ ] `settings.test.ts`, `product-state.test.ts` (`setProductState`, `removeDoc`), `product-sections.test.ts` (parsers, ranges, silent>remind rule, `copyForgeChecks`), `product-settings.test.ts`, `product-admin-fields.test.ts`, `readiness-fix.test.ts` (`saveReadinessFix`, `checkReadinessNow`), `workspace-delete*.test.ts` (archive/restore/purge), `providers*.test.ts`, `account-lock.test.ts`, `login-limits/login-rest/login-sessions.test.ts`, `oidc.test.ts`, `oidc-callback.test.ts` (error codes, session cookie, link refusal, role sync), `api-key.test.ts`, `people.test.ts`, `version.test.ts` (version strings), `writes-mockups.test.ts`, `memory-editor.test.ts` (line/heading/ticket-number rules, diff), `factory-lib.test.ts` (`isDimmed`, `workerOf`, STATUS words cover every status), `ticket-words.test.ts`, `ticket-ref-*.test.ts`, `hold-strip.test.ts`, `checks-panel.test.ts`, `conversations.test.ts`.
- [ ] `tests/ui/*`: `stage-navigation` (stage selection/`showsPanel`/`panelTab`), `board-relations`, `inbox-{brief,decision-card,entries,honest,pending,steer,thread}`, `decision-comment`, `request-rows`, `request-story`, `result-document`, `retro-outcome`, `releases-page`, `model-cost` (`gatewayAnalyticsUrl`), `connect-{bar,help}`, `breadcrumbs`, `card-caption`, `forge-hold-banner`, `sonner-action`, `chat-*`.
- [ ] `tests/core/{views-move,views-reorder,views-board,board-scope,views-no-session,views-status,views-run-page,sessions-view,steer,stop-run,archive-flow,decide,refine-flow,requests-flow,request-comments,retro-flow,release-*,memory-documents}.test.ts`: core behaviour behind the actions (other specs own them).
- [ ] Meta tests that touch these files: `lint-ui-rules.test.ts`, `no-comments.test.ts`, `forbidden-names.test.ts`, `render-no-forge.test.ts` (pages render without forge calls), `forge-write-imports.test.ts`.
- [ ] e2e (`apps/server/e2e`): `shell, factory, factory-reorder, board-lanes, board-relations, chunks, inbox-keys, inbox-steer, brief-chat, brief-grill, brief-mockup, ticket, ticket-relations, ticket-refs, ticket-suggestion, stage-navigation, result-proof, request, request-comments, request-story, requests-bauherr, requests-page, product-owner, releases-check, retro, memory-editor, repo-files, insights, settings, admin-pages, people, product-settings, readiness, connect, connection-webhook, session-connect, gateway, workspace-delete, oidc, conversation, comment-handover, copy-prompt, a11y, perf, perf-load, gallery, selects, reviewer`.

Behaviours to pin in Rust tests: PO 404 matrix; cookie names/ages; `seq` staleness; every guard-lists entry has an endpoint; settings admin-only; temp-password-once; last-admin protection; login lock semantics; every `{error}` string above.

## 9. Gotchas and open questions

1. JSX-returning actions (`moreCards`, `moreRequests`) mean row rendering is server-side today; port needs data-returning endpoints + SPA row rendering (`itemOf`, `RequestRow`). Rest of pages pass server-computed props into client components: the component spec must say which props are plain data.
2. `notFound()` vs `EmptyState` is inconsistent on purpose: ticket/run/conversation with bad id render an empty state (HTTP 200), request/product pages 404. Decide a uniform API semantic (404 JSON) and keep SPA messages.
3. `AutoRefresh` depends on `GET /api/changes?tables=` polling `{v}`; tables are `change-tables.ts` lists (records, events, stage_runs, mirror_items, mirror_checks, ticket_sources, connections, agent_sessions). Rust needs a change counter per table (Postgres `LISTEN/NOTIFY` or trigger version). SSE would replace polling.
4. Payload `overrideAccess:false` calls (settings writes) rely on Payload collection access rules (not read here: `apps/server/src/collections`). Port must re-implement them (admin-only writes, tenant isolation). Another spec owns collections; coordinate.
5. `user.tenants` + `assignments` encoded as Payload array fields; need explicit tables `account_workspaces`, `account_assignments(+products)` in the new schema.
6. Workspace archive filter `live` (src/lib/workspace-delete) hides archived workspaces from every page; `restoreWorkspace` and `RESTORE_DAYS` purge job are in other areas.
7. Temp passwords and API keys are returned once through `FormState.notice`; the SPA must show them from the response only (never persist).
8. `createWorkspace` / `createProductWithRepo` / `addRepository` are multi-write without a transaction (compensations); use a single sqlx tx in Rust.
9. `logout` bumps `sessionVersion` (kills all sessions of the user, not only this browser). Preserve or change deliberately.
10. `moveCard` result `{moved:false}` is silent when stage is done/unknown/no change; client optimistic order (`useOrder`) must reconcile.
11. `tokens.css` is generated at predev/prebuild by `scripts/tokens.ts` from `docs/design/tokens.json` and is not in git; SPA build needs the same step.
12. `login` accepts the Payload `error=1` and any unknown `error` as password error; `?error=oidc*` codes are a contract with the callback route.
13. `saveBauherr` GitHub-login validation fails open on forge errors (returns true) and only checks the first github connection of the workspace.
14. `audit` filter: uses Payload `like` with escaped `\ % _` (so effectively a literal substring match only if Payload adds wildcards: verify in Payload SQL; port should use `ILIKE '%'||escape||'%'`).
15. Open questions for the designer: (a) one JSON endpoint per action (69) or grouped REST resources; (b) keep `FormData` multipart for settings forms or JSON; (c) where to compute the inbox/ticket thread view models (Rust vs SPA); (d) whether PO area (`/requests*`) stays in the same SPA/session or splits; (e) `human_touches` (audit) retention and who writes it; (f) is `/runs/[id]` linked from external text (MCP, forge comments)? (g) `knowledgeRepo` / `knowledgeConnection` on workspace are typed in `session.ts` but unused in this scope: dead or used by memory/instruction files elsewhere?
