# Spec: ui-components (apps/server/src/app/(app)/components)

Scope: 357 files, 26338 lines, all `.ts`/`.tsx`. `apps/server/src/components` does not exist. Alias `@/*` -> `src/app/(app)/*` (tsconfig `paths`).
Method: every file classified by script (directive, imports, fetch/poll patterns, reachability from `src/`, `tests/`, `e2e/`). Key files read fully (AutoRefresh, conversation/*, request-api, useRequestSession, CommentRuntime, retro-adapter, brief-chat, use-outbox, use-ticket-decisions, use-paged-rows, useChunks, useOrder, useLaneMore, AppShell, BauherrOnly, AdminOnly, ConnectionWebhook, ChatTabBody, ReleaseSection, WorkspaceSwitcher, UserMenu, LeaveGuard, LegacyAnchors, tool-ui, MemoryEditor, StageView/FactorySections excerpts). The other ~330 files were classified by grep/script only, not read line by line. Visuals not described.

## Verdict (decides the SPA question)

- ~95% of the UI ports unchanged to Vite. Next coupling is thin: `next/link` (34 files, 42 `<Link>`, 1 `useLinkStatus`), `next/navigation` (23 files: `useRouter` 18, `usePathname` 4, `notFound` 1). No `next/image`, `next/headers`, `next/cache`, `next/dynamic`, `next/font`, `server-only`, `"use server"` inside this dir.
- Real blockers, 4 kinds:
  1. 12 async server components that `await` DB data (table in 6b).
  2. 41 imports of `"use server"` actions from `(shell)/**` (table in 6c); two of them (`moreCards`) return React nodes.
  3. `router.refresh()` (12 sites) used as the only cache-invalidation mechanism; replace by refetch/invalidation.
  4. Pages (outside this dir, other areas) pass server-built props and server actions (`logout`, `selectWorkspace`, `release`, `answer`) as props into components.
- No SSE, no EventSource, no WebSocket, no fetch streaming, no assistant-ui streaming transport. All chats are `useExternalStoreRuntime` with `isRunning:false`; the server writes messages, client re-reads. Only live mechanism: `AutoRefresh` polling `GET /api/changes`.

## 1. Purpose and file inventory

Purpose: React UI of the factory (board, ticket stages, inbox, request, memory/retro, releases, settings, connect, insights) plus shadcn `ui/` and the assistant-ui chat kit. Pages live in `(shell)/**` (other area); this dir is presentational + client behaviour.

Legend per file: `name(lines, C=has "use client" / s=no directive, +L next/link, +N next/navigation, +A imports a server action)`. `s` files containing hooks (19, listed below) are effectively client-only modules imported from client files.

### 1a. Totals by feature group

| Group | Files | Lines | "use client" | Notes |
|---|---|---|---|---|
| assistant-ui/ (elements 68, utils 3) | 71 | 8492 | 51 | generic chat kit; 67/71 reachable; 4 dead |
| ticket/ | 48 | 2875 | 21 | stage views, brief/result chat, relations, mockup viewers |
| ui/ (shadcn) | 35 | 2855 | 23 | 7 files dead; radix only here (lint rule) |
| (top) | 46 | 3134 | 25 | shell, sidebar, settings form kit, refs |
| inbox/ | 20 | 1474 | 20 | decision cards, thread, outbox, undo staging |
| factory/ | 30 | 1366 | 14 | board lanes, dnd-kit reorder, paging |
| request/ | 18 | 1043 | 9 | request composer/timeline/rows |
| product/ | 13 | 797 | 2 | per-product settings sections |
| stage/ | 10 | 762 | 4 | run feed, steer/stop |
| memory/ | 11 | 671 | 5 | CodeMirror editor, versions, scope |
| retro/ | 13 | 668 | 10 | retro chat, outcome, proposals |
| releases/ | 10 | 550 | 0 | release notes/control, past versions |
| connect/ | 13 | 545 | 3 | first-look / connect bar / agent keys |
| insights/ | 5 | 400 | 0 | cost tables, filters |
| conversation/ | 6 | 267 | 4 | generic conversation runtime + REST client |
| people/ | 4 | 238 | 0 | |
| gateway/ | 2 | 75 | 0 | |
| connections/ | 1 | 62 | 0 | |
| models/ | 1 | 64 | 0 | |
| **Total** | **357** | **26338** | **191** | 166 files without directive |

Effectively-client files without the directive (hooks/handlers inside): SettingsFormState.ts, retro/retro-adapter.ts, memory/editor-view.ts, memory/MemoryFooter.tsx, conversation/conversation-adapter.ts, ticket/DecisionComment.tsx, ticket/ViewerPicture.tsx, ticket/useComment.ts, ticket/ViewerBar.tsx, assistant-ui/elements/{data-table-hooks.ts, media-hooks.ts, approval-card.parts.tsx, option-list-types.ts, image-utils.ts, use-pinned-scroll.ts, option-list-selection.ts, tool-fallback-approval-model.ts, data-table-views.tsx}, assistant-ui/utils/useIsomorphicLayoutEffect.ts.

Full per-file list with line counts: appendix A at the end.

## 2. Public surface (used by other areas)

Consumers are `(shell)/**` pages/layouts and tests. Exports that cross the dir boundary:

| Export | Used by | Contract |
|---|---|---|
| `AppShell` (AppShell.tsx) | `(shell)/layout.tsx` | props: `AppSidebar` props + `defaultOpen:boolean`, `version:string`, `holds:NoAgentHold[]\|null`, `children`. Renders skip link, `ConnectBar`+`AutoRefresh(SESSION_TABLES)` iff `holds` non-null |
| `AppSidebar` props | layout | `{email, admin, productOwner, waitingOnYou:number, workspaces:{slug,name}[], current?:string, logout:()=>Promise<void>, selectWorkspace:(slug)=>Promise<void>}` (server actions as props) |
| `AutoRefresh({tables, ms=5000})` | AppShell, many pages | polls `/api/changes?tables=a,b`; see 3.1 |
| `BauherrOnly`, `AdminOnly` | page wrappers | server gates: `requireBauherr()`; admin adds `isAdmin()` else `notFound()` |
| `TicketRef`, `RefText` | board cards, ticket pages | async; resolve `#n` through `ticketRefs()` (request-cached workspace map) |
| `ChatTabBody`, `StageView` | ticket page | async; load steer conversation + messages |
| `FactoryCapacity/Actions/Body` | `(shell)/page.tsx` | async; await a `factory` promise (streamed with Suspense) |
| `ReleaseSection` | releases page | async; `releasePanel()` |
| `ConnectionWebhook`, `AlertsSection` | settings pages | read `publicUrl()` (env `PUBLIC_URL`, default `http://localhost:3000`) |
| `CommentRuntime`, `useConversationRuntime`, `useRequestSession`, `conversationApi`, `requestApi` | pages/other components | REST clients, 3.3 |
| `moveCard`, `moreCards`, `moreInbox` callers: `useOrder`, `useLaneMore`, `usePagedRows` | board/inbox | 6c |
| `SIDEBAR_COOKIE='sidebar_state'` | `(shell)/layout.tsx` | cookie read server side for `defaultOpen` (`!== 'false'`) |

DB access in this dir: none directly. All DB/forge/LLM access is behind core/ view loaders (async server components) and server actions. `payloadClient()` is called in ChatTabBody, ReleaseSection only.

Server coupling (items b, c, d of the brief): section 6. Polling/streaming/chat transports: section 3.1, 3.3, 6d.

## 3. State machines and invariants (client behaviour with constants)

### 3.1 AutoRefresh (AutoRefresh.tsx)
- Constants: `QUIET_MS=1500`, default poll `ms=5000`, busy selector `[aria-busy="true"]`.
- Request: `fetch('/api/changes?tables=<csv>', {cache:'no-store'})` -> `{v:number, stamps:{table:ms|null}}`; `v` = max stamp. Non-ok/invalid -> ignore.
- Server contract (route.ts, other area): auth = bauherr person, not product owner else 401; no workspace -> `{v:0,stamps:{}}`; unknown table -> 400 `{error:'unknown table'}`. Tables enum `CHANGE_TABLES`: records, events, stage_runs, mirror_items, mirror_checks, ticket_sources, connections, agent_sessions. Stamp = `max(updated_at)` per table where workspace_id; `ticket_sources` = `greatest(max(imported_at), max(facts_at))`.
- Presets (lib/change-tables.ts): BOARD_TABLES (7, no mirror_checks), TICKET_TABLES (records, events, stage_runs, mirror_items, mirror_checks), SOURCE_TABLES (ticket_sources, mirror_items, records, events), SESSION_TABLES (agent_sessions, stage_runs; used by AppShell).
- State: `seen` (last v, null at start), `stale` (true if tab hidden at mount), `touched` (timestamp of last pointerdown/keydown, capture phase), `busy` (router transition pending).
- Poll runs at mount, every `ms`, and on `visibilitychange`. Skips when tab hidden or `busy`.
- Transition: `changed = stale || (seen !== null && v !== seen)`. If `changed` and `interacting` (now - touched < 1500 ms OR any `[aria-busy=true]` in DOM) -> return WITHOUT updating `seen` (retry next tick). Else `stale=false; seen=v; if changed -> router.refresh()` inside `useTransition`.
- First poll only records `seen` (no refresh).
- Port: replace `router.refresh()` by invalidating the page's queries; keep the quiet-window and aria-busy guard.

### 3.2 Pending decision staging with undo (inbox/use-pending-decisions.ts + use-ticket-decisions.ts)
- `Staged = {key, recordId, number, receipt, input, comment?, steered?}`.
- `UNDO_MS=6000` (lib/inbox-words). Stage -> toast `"<receipt> on #<number>"` with action `Undo` (toast id = key, duration UNDO_MS) -> write after delay unless undone.
- Invariants pinned by tests/ui/inbox-pending.test.ts: nothing written before delay; undo cancels before write; commit once at timeout and advance to next ticket; commit immediately when the owner switches thread (no advance); undo offer ends as soon as decision is written; commit on page leave; on refusal card returns and the reason is shown (`onError` -> `toast.error`).
- `run`: no comment -> `decideTicket(input)` -> `.error ?? null`; with comment -> `sendComment(recordId, comment)` = `startRequestConversation(recordId)` then `commentOnRequestAction({recordId, conversationId, text, fileIds:[]})`.
- `onUndo`: if `steered` -> `noteUndone(recordId)` then `router.refresh()`. `onSettled` -> `router.refresh()`.
- Options sentinel `OWN_ANSWER='own-answer'` (core/decisions).

### 3.3 Chat runtimes (all assistant-ui `useExternalStoreRuntime`, `isRunning:false`)

| Runtime | File | Messages from | Send |
|---|---|---|---|
| generic conversation | conversation/useConversationRuntime.ts | `GET /api/conversations/:id` after each send | `POST /api/conversations/:id` `{text,fileIds}` then reload list |
| request draft | request/useRequestSession.ts | `GET/POST /api/requests/:id` returns `{messages, draft}` | actions `message|type|send|join|close`; creates conversation lazily |
| ticket comment | ticket/CommentRuntime.tsx | props `messages` | `onSend(text,fileIds)` prop (server action wired by pages) |
| inbox thread | inbox/InboxThread.tsx + use-outbox.ts | server-rendered `ThreadModel` (lib/inbox-thread) | `steerTicket({recordId,text})` server action; optimistic "sending-<ts>" user msg cleared when `thread.id` or `messages.length` changes |
| brief refine | inbox/brief/brief-chat.ts | thread model | `answerBriefQuestion`, `commentOnMockup`, `retryRefinement` actions; `sending` cleared on thread change |
| retro | retro/RetroThread.tsx + retro-adapter.ts | server entries | `sendMessageAction(retro,text)` with `useOptimistic` |

Facts:
- Tool names rendered as custom tool UIs: `decision`, `brief_question`, `refine_turn`, `refine_failed`, `refine_down` (lib/inbox-thread), `intent`, `proposal` (lib/inbox-steer), `retro_figures`, `propose_change` (retro-adapter). These are synthetic tool-call parts built from DB rows, not LLM tool calls from a stream. Port must emit the same part shapes in the JSON thread model.
- `withToolStates`: failed (`isError` or `status.type==='incomplete'`) or `running` -> falls back to generic `ToolFallback`.
- Request flow: first message/upload creates conversation via `POST /api/requests {workspace, product}` -> `{id}`, then `history.replaceState(null,'', '/requests/new?draft=<id>')`. Concurrent creates share one promise (`creating` ref). Upload then refreshes state via `GET /api/requests/:id`.
- `RequestAction`: `{action:'message',text,fileIds}` | `{action:'type', type:'bug'|'change'|'question'|'chore'}` | `{action:'send'|'join'|'close'}`.
- Error text on non-ok: body `{error:string}` else `"The factory refused the request (<status>)."`.

### 3.4 Attachments (conversation/conversation-adapter.ts)
- Limits (core/conversations/limits): `FILE_MAX_BYTES=10*1024*1024`; `FILE_TYPES = image/png, image/jpeg, image/webp, application/pdf, text/plain, text/markdown, text/csv`.
- Client refusal messages: `"The file is larger than 10 MB: shrink it."`, `"Only images (PNG, JPEG, WebP), PDF and text files can be attached."`.
- Upload: `POST /api/conversations/:id/files`, headers `Content-Type: <file.type>`, `X-File-Name: encodeURIComponent(name)`, body = raw File. Response `{id,name,contentType,bytes}`. File URL `/api/conversations/:cid/files/:fid`. Comment files use the same URL (`commentFileUrl`).
- Ticket images: `GET /api/attachments/:id` (HTML mockups fetched as text via `useHtml`, shown in sandboxed iframe `srcDoc=sandboxedDoc(html)`).

### 3.5 Paging (useChunks, MAX_WINDOW=1000, INBOX_PAGE=50, LANE_PAGE=30, REQUEST_PAGE=50)
- `useChunks(first, pageSize, fetchAfter)`: keeps `loaded` chunks; `load()` appends next page via cursor. When `first` cursor changes (server refresh) and items were loaded, refetches ONE chunk of size `min(loaded.length, 1000)` from the new `first` (replaces, keeps window); if `first===null` clears.
- Inbox cursor `{updatedAt: ISO, id:int>0, blocked:bool}`, group `'you'`; returns `{rows, cursor|null}`, cursor null when `rows.length !== limit`.
- Lane cursor `{rank:number, enteredAt: ISO, id}`; stage excludes `done`; scope `{stage, show, product?, relation?, parent?:'with'|'without'}`; limit 1..1000 default 30. Dedup by item id against first page. Cards are `blockingFirst()` ordered.

### 3.6 Board reorder (factory/useOrder.ts)
- `moveCard(recordId, afterId|null) -> {moved:boolean}`. Optimistic reorder; on `moved:false` or throw -> `failed=true`; always `router.refresh()` after. Status string: `"Moved <label> to position <n> of <max(total, order.length)>"`. Keyboard grip focus restored via `[data-card="<id>"] [data-card-grip]`.

### 3.7 Misc timers
- `stage/Ticking`: 1 s interval counter from `since`. `ticket/ChecksPanel`: tick for waited time; notice with PR link from 10 minutes without check (test). `ForgeHoldBanner`: auto-hides when hold ends, refreshes once (test). `inbox/brief` flash `FLASH_MS=2200`. `LeaveGuard`: capture-phase click guard, same-origin internal anchors only (no modifiers, no `target`!=_self, no `download`), dialog "Leave without saving?" Stay/Discard -> `router.push`.
- `LegacyAnchors`: `MOVED={tiers:'/settings/models#tiers', health:'/settings/health'}` -> `router.replace` by `location.hash`.
- Theme: `localStorage['bauherr-theme']` (absent = system), sets `data-theme` on `<html>`. Sidebar: `document.cookie sidebar_state=<bool>; path=/; max-age=31536000; samesite=lax`.

## 4. Persisted data touched

This dir persists nothing itself. Browser state: `localStorage bauherr-theme`, cookie `sidebar_state`. Server tables are reached through the server actions/loaders (other area specs). Table names seen in this dir: change-poll tables (3.1) and core view types: board cards (`core/views/board`), lanes, ticket view (`core/views/ticket`), run feed, release panel/notes, requests/conversations/comments/files, retro schema (Opening, Proposal), instruction files, readiness, alerts, intake facts, steer conversations, mirror checks.

## 5. Config

- `PUBLIC_URL` (via `lib/oidc.publicUrl()`, default `http://localhost:3000`): webhook URL `${PUBLIC_URL}/api/hooks/:connectionId`, alert URL `${PUBLIC_URL}/api/alerts/:productId` shown to the user. Both computed server-side in a server component today; in the SPA expose via a config/bootstrap endpoint.
- Poll interval 5000 ms (prop), quiet 1500 ms, undo 6000 ms, flash 2200 ms, page sizes above.
- Webhook event lists are hard-coded in ConnectionWebhook.tsx (`github` 8 events, `gitlab` 5 events); secret field label: github `Secret`, gitlab `Secret token`.

## 6. Coupling to Next/Payload/Node (port must replace)

### 6a. next/* (counts per API)

| API | Files | Sites | Replacement |
|---|---|---|---|
| `next/link` default `Link` | 34 | 42 `<Link>` | `react-router` `Link` / `<a>` |
| `next/link` `useLinkStatus` | 1 (LinkPending.tsx, used in AppSidebar, SettingsNav) | 1 | router `useNavigation().state` or drop (it emits `aria-busy`, which AutoRefresh reads) |
| `next/navigation` `useRouter` | 18 | `refresh()` 12, `push()` 6, `replace()` 1 | `navigate()`; `refresh()` -> query invalidation |
| `next/navigation` `usePathname` | 4 (AppSidebar, SettingsNav, Breadcrumbs, connect/MeasuredBar) | 4 | `useLocation().pathname` |
| `next/navigation` `notFound` | 1 (AdminOnly) | 1 | 404 route element |
| `next/image`, `next/headers`, `next/cache`, `next/dynamic`, `next/font`, `next/script`, `server-only`, `unstable_*`, `revalidate*` | 0 | 0 | none |
| React 19 form features: `useActionState` 6 (SettingsForm, product/ReadinessActions x3), `useFormStatus` 2 (NextStepBar, retro/StartButton), `useOptimistic` 2 (RetroThread), `<form action={fn}>` 9 sites, `useTransition` in 15 files | | | keep React 19 in the SPA; `action` becomes a client function calling JSON API (`FormData` kept) |
| dynamic `import('mermaid')` | 1 (ticket/MermaidBlock.tsx, `securityLevel:'strict'`) | | Vite code-split, unchanged |

Files with `next/link` or `next/navigation` are flagged `+L`/`+N` in appendix A.

### 6b. Server-only code in components (runtime, not type-only)

| Component | Kind | What it imports/does |
|---|---|---|
| BauherrOnly.tsx | async server | `lib/session.requireBauherr()` (next/headers cookies, payload) |
| AdminOnly.tsx | async server | `requireBauherr()`, `lib/settings.isAdmin()`, `notFound()` |
| RefText.tsx | async server | `lib/refs.ticketRefs()` -> `core/views/refs.loadTicketRefs(payload, workspaceId)` -> Map byId/byMention |
| TicketRef.tsx | async server | `ticketRefs()` + `STAGE_NAMES`; renders `TicketRefPopover` (client) |
| factory/TicketCard.tsx | async server | renders `TicketRef` (async) so needs RSC; otherwise pure |
| factory/FactorySections.tsx | 3 async server (FactoryCapacity, FactoryActions, FactoryBody) | `await factory` promise from page (Suspense streaming); `countShows`, `FilterButton` |
| ticket/ChatTabBody.tsx | async server | `payloadClient()`, `core/steer/store.findSteerConversation(payload, workspace, recordId)`, `core/conversations/store.listMessages`, `lib/refs.ticketRefs`, `lib/inbox-thread.threadOf`, `lib/ticket-result.resultModelOf`, `core/record/diff.diffLines/driftOf` |
| stage/StageView.tsx | async server | no await in body itself; async only to render `ChatTabBody`; picks panel/Past/Ship/RunsView |
| releases/ReleaseSection.tsx | async server | `payloadClient()`, `core/releases/panel.releasePanel`, passes server actions `releaseAction`,`answerReleaseAction` as props to client `ReleaseControl` |
| ConnectionWebhook.tsx | sync server | `lib/oidc.publicUrl()` (process.env), server action `createWebhookSecret` |
| product/AlertsSection.tsx | server/client mix | `lib/oidc.publicUrl()`, `core/alerts/store` (type), actions `createAlertSecret`,`saveAlerts` |
| AppShell.tsx / AppSidebar props | server | receives `logout`, `selectWorkspace` server actions |

Value imports from core/ and lib/ that are PURE (safe to share or reimplement in TS/Rust-generated types): `core/caps`, `core/limits`, `core/decisions` (OWN_ANSWER), `core/memory-sections` (SECTIONS), `core/retro/changes` (applyChange, undecidedCount), `core/retro/schema`, `core/intake/facts` (REQUIRED_FIELDS), `core/intake/select` (INTAKE_LABEL), `core/readiness/checks` (describeChange), `core/readiness/release-checks` (RELEASE_CHECK_IDS), `core/releases/forge-text`, `core/releases/notes-areas`, `core/releases/version`, `core/run/steps` (planProgress), `core/views/run-feed` (isLive), `core/views/board` (laneCursor), `core/refine/refs` (partOf), `core/requests/comments` (commentFileUrl), `core/conversations/limits`, `core/instruction-files`, `lib/path-sets`, `lib/people` (assignmentWords), and in `(app)/lib/`: format, status-words, factory, stage, ticket, ticket-words, ticket-result, request-words, retro, retro-start, inbox-*, insights, memory-checks, memory-diff, new-product, product-sections, question-facts, connect-phase, connect-prompt, board-relations, chunks, change-tables. Some of these modules also import `payload`/`@payloadcms/db-postgres` (core/intake/held: `payload` type; core/views/board; core/views/refs; core/views/ticket; core/views/lanes; core/views/stats; core/views/holds; core/views/rows, core/record/store, core/conversations/store, core/steer/store, core/requests/comments, core/releases/{live,merged,panel,view}, core/readiness/{last-check,view}, core/alerts/store, lib/session, lib/settings, lib/webhook, lib/refs, lib/factory (type), lib/inbox-thread (imports conversations/store)). Components import those mostly with `import type` (erased); the contract the SPA needs is the TYPE shape of each view (board card, ticket view, request story, etc.) = the JSON the Rust API must serve.

Type-only imports of core views (shape contracts the Rust API must serve): `core/views/{board, card-meta, cost-view, first-look, holds, insights-page, instruction-files, lanes, model-cost-view, positions, product-settings, refs, relations, request-list, request-status, request-story, rows, run-feed, sessions, someday, stats, status, ticket, ticket-parts, ticket-relations, time-split}`, `core/{events(Stage), refine/view, readiness/view, record/schema, releases/{live,merged,notes,panel,view}, requests/{view,questions}, retro/schema}`.

### 6c. Server actions called from components (all `"use server"`; port to JSON endpoints)

Return types as in source; actions with `FormState` signature `(prev, FormData)` are used with `useActionState`; `FormState` (lib/settings) = `{error?, notice?, fields?: Record<string,string>, ...}` (read `lib/settings` for the exact shape; `useFieldError(name)` reads `fields[name]`).

| Action (file in `(shell)/`) | Called by | Signature / return |
|---|---|---|
| `moveCard` (actions.ts) | factory/useOrder | `(recordId, afterId\|null) -> {moved}` |
| `moreCards` (lane-actions.tsx) | factory/useLaneMore | `(scope+cursor+limit) -> {items: Item<ReactNode>[], cursor}` RETURNS RENDERED REACT NODES (`itemOf(card, show)` -> `TicketCard`, async RSC). Port: return JSON cards and render on client |
| `moreInbox` (inbox/actions.ts) | inbox/use-paged-rows | `(cursor, limit=50) -> {rows: InboxRow[], cursor}`; auth `currentWorkspace`; invalid -> `notFound()` |
| `steerTicket(raw)`, `noteUndone(raw)` (inbox/steer.ts) | use-outbox, use-ticket-decisions | `SteerResult {error?, outcome?}`; undo note |
| `decideTicket(raw)` (tickets/actions.ts) | use-ticket-decisions, ticket/DecisionForm, stage/BackToBrief | `DecisionResult {error?}` |
| `archiveTicket`, `discardTicket`, `restoreTicket` (tickets/archive-actions.ts) | ticket/DropTicket, RestoreControl | `ArchiveResult` |
| `answerBriefQuestion`, `commentOnMockup`, `retryRefinement` (tickets/refine-actions.ts) | inbox/brief/brief-chat | `RefineResult {error?, failed?}` |
| `addTicketRelation`, `removeTicketRelation`, `searchRelationCandidates` (tickets/relation-actions.ts) | ticket/RelationsBox | `RelationResult`, `Candidate[]` |
| `steerRun`, `stopTicketRun`, `restartTicketRun` (tickets/run-actions.ts) | stage/SteerBox, StopRun, factory/RestartButton | `RunActionResult` |
| `startRequestConversation(recordId)`, `commentOnRequestAction(raw)`, `chooseRequestProduct(product)` (requests/actions.ts) | request/RequestComposer, ProductSwitcher, lib/inbox-send | `number`, `CommentResult`, void |
| `saveDocumentAction(raw)` (memory/document-actions.ts) | memory/MemoryEditor | `DocumentResult {error?}` input `{...DocumentChoice, body}` |
| `startRetroAction(form)`, `prepareOpeningAction(retro)`, `sendMessageAction(retro,text)`, `acceptProposalAction(retro,id)`, `toOutcomeAction`, `decideChangeAction`, `editChangeAction`, `decideTicketAction`, `applyRetroAction` (memory/retro/actions.ts) | retro/* | `ActionResult {error?}`; `OutcomeResult` |
| `writeNotesAction`, `editNoteAction`, `addNoteAction`, `removeNoteAction`, `releaseAction`, `answerReleaseAction` (releases/actions.ts) | releases/* (all `FormData`) | void (redirect/revalidate style; read file) |
| settings/actions.ts: `addRepository`, `changeRole`, `removeDoc`, `saveAssignment`, `saveBauherr`, `unlockBauherr`, `createProductWithRepo`, `repositoriesOf(connection)->string[]\|null`, `deleteWorkspace`, `revokeOwnAgentKey`, `saveConnection`, `savePathSets`, `updatePricesNow`, `verifyConnection` | DeleteWorkspace, SettingsConnectionForm, NewProductForm, PricesStatus, PersonActions, ConnectionsTable, RemoveDoc, RepositorySection, GatesSection, AgentKeyTable | mix of `FormState` and `{error?}` |
| settings/products/[id]/actions.ts: `saveExecutor`, `saveReleaseMode`, `saveIntake`, `saveGates`, `saveProof`, `copyForgeChecks`, `saveReadinessFix`, `checkReadinessNow`, `makeReadinessTicket` | product/*, connect/RepositoryOffers | `(prev: FormState, fd: FormData) -> FormState` |
| settings/products/[id]/alerts.ts: `saveAlerts`, `createAlertSecret` | product/AlertsSection | FormState |
| settings/state-action.ts `setProductState`; settings/webhook-action.ts `createWebhookSecret` | ProductStateForm, ConnectionWebhook | FormState; secret shown once (`noticeHint="Shown once..."`) |
| layout actions `logout`, `selectWorkspace(slug)` | UserMenu, WorkspaceSwitcher (via props) | void |

41 call sites in 36 component files; 18 action modules. Auth/validation for every action lives server-side (zod parse; `notFound()` on bad input) and must stay there.

### 6d. REST endpoints called by components (already JSON, port as-is)

| Method path | Caller | Request | Response |
|---|---|---|---|
| GET `/api/changes?tables=` | AutoRefresh | | `{v, stamps}` |
| POST `/api/conversations` | conversationApi.create | `{workspace?, title, recordId?}` | `{id}` |
| GET `/api/conversations/:id` | conversationApi.messages | | `{messages:[{id,role:'user'\|'assistant',text,createdAt,files:[{id,name,contentType,bytes}]}]}` |
| POST `/api/conversations/:id` | conversationApi.send | `{text, fileIds}` | `{id}` |
| POST `/api/conversations/:id/files` | conversationApi.upload | raw body, `Content-Type`, `X-File-Name` | file object |
| GET `/api/conversations/:cid/files/:fid` | attachment URLs (img/pdf/text) | | bytes |
| POST `/api/requests` | requestApi.create | `{workspace, product}` | `{id}` |
| GET `/api/requests/:id` | requestApi.state | | `{messages, draft: DraftView\|null}` |
| POST `/api/requests/:id` | requestApi.act | `RequestAction` | same as GET |
| GET `/api/attachments/:id` | ticket/use-html, image viewers | | bytes / HTML |

Other `/api/*` strings in this dir are display-only: `/api/hooks/:id`, `/api/alerts/:productId`. Form GETs: `<form action="/releases" method="get">` (ProductPicker), `<form action="/insights" method="get">` (insights/Filters): SPA must read these from query params.

### 6e. Inter-area coupling
- Pages in `(shell)/**` are the callers; they pass server-loaded view models. SPA needs one JSON loader per page matching those views.
- `lib/*` (31+ view-model modules in `(app)/lib`) hold the pure builders (`threadOf`, `rowOf`, `resultModelOf`, ...) that components assume were run on the server. They can run in the client if the API returns raw views; decision for the designer (see 9).
- Lint rules (`tests/lint-ui-rules.test.ts`): raw `<button>` outside `ui/` fails and names the shadcn component; Radix imports outside `components/ui` fail; `chat-surfaces` test: every chat surface must render through `@assistant-ui/react`.

## 7. Reduce candidates

| Item | Lines | Evidence | Conf |
|---|---|---|---|
| assistant-ui/elements/error-state.tsx | 66 | zero importers in src/tests/e2e | high |
| assistant-ui/elements/suggestions.tsx | 56 | zero importers | high |
| assistant-ui/elements/tool-call.tsx | 96 | zero importers | high |
| assistant-ui/elements/tool-error.tsx | 105 | zero importers | high |
| inbox/use-sticky-top.ts | 25 | zero importers | high |
| request/CommentList.tsx + request/CommentFiles.tsx | 56+22 | CommentList has no importer (a test string-matches its path only, no import); CommentFiles only imported by CommentList | medium |
| ticket/DecisionForm.tsx + DecisionComment.tsx + useComment.ts | 135+69+51 | DecisionForm imported only by `tests/ui/decision-comment.test.ts`; the other two only by DecisionForm. Superseded by inbox decision cards + `use-ticket-decisions` | medium (check `ticket/CommentRuntime` consumers first: it stays) |
| ui/form.tsx (react-hook-form + zod resolvers) | 167 | zero importers; sole user of `react-hook-form` | high |
| ui/hover-card.tsx | 43 | zero importers | high |
| ui/resizable.tsx (react-resizable-panels) | 52 | zero importers | high |
| ui/scroll-area.tsx | 57 | zero importers | high |
| ui/tabs.tsx | 90 | zero importers (memory editor draws own tabs with `role=tabpanel`) | high |
| ui/toggle-group.tsx + ui/toggle.tsx | 83+46 | toggle-group zero importers; toggle only used by toggle-group | high |
| Total dead (high+medium) | about 1200 lines, 17 files | script reachability from src + tests + e2e | |
| Dependencies that disappear with the dead files | `react-hook-form`, `react-resizable-panels`, radix hover-card/scroll-area/tabs/toggle(-group) | | high |
| assistant-ui kit breadth (68 elements, 8.4k lines = 32% of dir) | | 20 elements are reached from outside the kit; the rest (audio-player, video-player, chart.parts, data-table-*, todo-list(.parts), approval-card.parts, option-list-*, tool-fallback-*) are reached only via `ToolFallback` generic tool rendering or retro screens. Since no LLM tool stream reaches the client (3.3), generic tool-call UIs for audio/video/chart/data-table may be speculative. Needs usage check against which tool names the Rust server will still emit | low |
| Duplicate REST clients: `conversationApi` and `requestApi` share `parsed`/`failure`/json helper | ~30 | two copies of the same error-parsing function | medium |
| Server-action indirection: `lib/inbox-send.sendComment` wraps two actions (start conversation + comment) per comment | 5 | collapse into one endpoint | medium |
| `LegacyAnchors` (hash redirects `#tiers`, `#health`) | 14 | legacy-compat; keep only if old links matter | low |
| `useIsomorphicLayoutEffect` | in assistant-ui/utils | needed only for SSR; a SPA has no SSR | medium |
| `SettingsFormState.ts`/`useFieldError` context | 6 | needed only while `useActionState` used | low |

## 8. Tests covering this area (port must keep these behaviours)

Unit/UI (bun + happy-dom, `tests/ui/*.test.ts`, render with React server rendering):
- [ ] before-after.test: BeforeAfter component
- [ ] board-relations.test: relation filters/groups (`lib/board-relations`)
- [ ] breadcrumbs.test: Breadcrumbs derive from pathname
- [ ] card-caption.test: factory/card-caption
- [ ] chat-height.test: `ticket/use-chat-height`
- [ ] chat-surfaces.test: every chat surface imports `@assistant-ui/react`
- [ ] connect-bar.test, connect-help.test: ConnectBar holds; ConnectHelp prompt
- [ ] decision-comment.test: `ticket/DecisionForm` (dead-candidate; drop test with component)
- [ ] diff-block.test: DiffBlock lines
- [ ] forge-hold-banner.test: banner disappears when the hold ends, one refresh; ended hold not shown
- [ ] html-mockup.test: `ticket/mockup-doc` `sandboxedDoc`
- [ ] image-gallery.test: ImageGallery
- [ ] inbox-brief/decision-card/entries/honest/pending/steer/thread tests: thread model, undo staging (3.2), merge/neighbour of rows, honest receipts
- [ ] model-cost.test: insights/ModelCost
- [ ] releases-page.test: release views
- [ ] request-rows/request-story tests: RequestRows, RequestTimeline/NowBox
- [ ] result-document.test: ResultDocument criteria/proof words
- [ ] retro-outcome.test: RetroOutcome
- [ ] sonner-action.test: toast action uses accent tokens (CSS)
- [ ] stage-navigation.test: stage/tab selection rules (query -> stage, waiting stage, Ship on merge failure, legacy tab links)
- Top-level: `tests/hold-strip.test.ts` (HoldStrip renders nothing without holds; idle Runner named in text), `tests/checks-panel.test.ts` (checks listed with state; log links open in new tab; waited time; 10-minute notice with PR link), `tests/ticket-ref-text.test.ts` (known #n -> link with title; titles cut at 60 chars with ellipsis; unknown stays text; hash in word/path ignored), `tests/memory-editor.test.ts` (toolbar shortcuts, list continue/indent/remove on Enter/Tab, live checks flag ticket numbers and non-stage headings, line count equals Save count, preview equals stored text, version diff marks +/- with one line of context, scope offers Factory/Workspace/each Product), `tests/lint-ui-rules.test.ts`, `tests/conversations.test.ts` (conversation API), `tests/changes-route.test.ts`, `tests/attachments-routes.test.ts`, `tests/request-*guard*.test.ts` (routes).
- E2E (`apps/server/e2e/*.spec.ts`, Playwright; all hit pages, so they carry over to the SPA): a11y, admin-pages, board-lanes, board-relations, brief-chat, brief-grill, brief-mockup, chat-behaviour, chunks, comment-handover, connect, connection-webhook, conversation, copy-prompt, factory-reorder, factory, gallery, gateway, inbox-keys, inbox-steer, insights, memory-editor, oidc, people, perf*, product-owner, product-settings, readiness, releases-check, repo-files, request*, result-proof, retro, reviewer, selects, session-connect, settings, shell, stage-navigation, ticket*, workspace-delete.

## 9. Gotchas and open questions

1. `moreCards` returns React elements across the server-action boundary. SPA needs a JSON lane endpoint and client-side `itemOf`/`TicketCard`. `TicketCard` itself is async only because `TicketRef` awaits `ticketRefs()`; give the SPA a workspace-level `refs` query (byId/byMention maps) held in a context to make `TicketRef`, `RefText`, `TicketCard` synchronous.
2. All "refresh" semantics (12 `router.refresh()`) rely on RSC re-render of the whole page. Replace with a query-key map per page (BOARD/TICKET/SOURCE/SESSION table presets already define the invalidation sets); decide polling stays (it is the only liveness) or move to SSE. Port keeps `/api/changes` stamps as-is, cheapest.
3. Server actions carry authz + zod validation. Each becomes a JSON endpoint; keep the `{error?:string}` result shape since components read `result.error` and show it in toasts/inline.
4. `FormState` / `useActionState` forms (SettingsForm kit, readiness actions) use field errors by name (`fields[name]`) and once-shown secrets (`noticeHint`, `copy`): keep these response shapes.
5. React-node-bearing props: `ReleaseControl` receives actions as props; `Item<ReactNode>` in `useOrder` holds rendered nodes; `AppShell` children. Refactor to data props.
6. Cookie `sidebar_state` is read on the server for `defaultOpen`; SPA reads `document.cookie` (or localStorage) at boot.
7. Query-string-driven state is used widely (`?draft=`, stage query, `/insights`, `/releases` GET forms, `filterHref`, `stageHref`, `insightsHref`, `somedayHref`): the SPA router must treat search params as state and `history.replaceState` use in `useRequestSession` must be router-aware.
8. Several `(app)/lib/*` modules (e.g. `inbox-thread`, `factory`, `settings`, `refs`, `webhook`) mix pure builders with `payload`/`session` imports; splitting is needed before they can ship to the browser. Shared types between Rust and TS: generate from Rust (ts-rs/specta) or hand-write per view; ~30 view types listed in 6b.
9. Streaming chat is absent today. If the Rust runner will stream assistant text, the assistant-ui runtime would change from `useExternalStoreRuntime` polling to a streaming adapter; this is a product decision, not required for parity.
10. `ui/*` uses the umbrella `radix-ui` package; lint test forbids Radix outside `ui/`. Keep the rule or drop the lint test with the Next lint config.
11. Tests rendering components via happy-dom import components directly by path; the Vite move must keep paths or update the ~45 test imports.
12. Open: keep `LegacyAnchors`? keep `assistant-ui` generic tool UIs (audio/video/chart/data-table)? delete DecisionForm chain with its test? decide in reduce pass.

## Appendix A: per-file inventory (lines, C=use client, s=none, +L next/link, +N next/navigation, +A server action import)

**(top)/** 46 files, 3134 lines, 25 client
AdminOnly.tsx(9s+N), AppFooter.tsx(18s), AppShell.tsx(54s), AppSidebar.tsx(119C+LN), AssignmentFields.tsx(97C), AutoRefresh.tsx(57C+N), BauherrOnly.tsx(7s), Breadcrumbs.tsx(80C+LN), CommandMenu.tsx(108C+N), ConnectionWebhook.tsx(60s+A), CopyButton.tsx(24C), DeleteWorkspace.tsx(129C+A), EditDrawer.tsx(20s), EmptyState.tsx(15s+L), LeaveGuard.tsx(55C+N), LegacyAnchors.tsx(14C+N), LinkPending.tsx(7C+L), LiveDot.tsx(13s), NewProductForm.tsx(143C+A), NextStepBar.tsx(162C+L), PageFrame.tsx(5s), PageTitle.tsx(25C), ProductForms.tsx(34s), RefText.tsx(6s), RefTextView.tsx(26s), SettingsConnectionForm.tsx(220C+A), SettingsField.tsx(132C), SettingsForm.tsx(234C), SettingsFormState.ts(6s), SettingsMultiPick.tsx(163C), SettingsNav.tsx(37C+LN), SettingsParts.tsx(122s), SettingsPickers.tsx(166C), ShellHeader.tsx(33C), StatusChip.tsx(12s), ThemeToggle.tsx(88C), TicketRef.tsx(18s), TicketRefPopover.tsx(66C+L), Time.tsx(5s), UserMenu.tsx(51C), WordBadge.tsx(16s), WorkspaceSwitcher.tsx(116C+L), icons.tsx(190s), nav-items.ts(66s), skeletons.tsx(65s), useChunks.ts(41C)

**assistant-ui/elements/** 68 files, 8358 lines, 51 client
approval-card.parts.tsx(216s), approval-card.tsx(71C), artifact-card.tsx(95C), attachment-preview.tsx(38C), attachment-state.ts(37C), attachment.aui.tsx(109C), audio-player.tsx(173C), chart.parts.tsx(166s), chart.tsx(38C), code-diff.tsx(63C), collapsible-root.tsx(16C), data-table-format.ts(93s), data-table-hooks.ts(53s), data-table-sort.ts(50s), data-table-types.ts(81s), data-table-value.tsx(183s), data-table-views.tsx(192s), data-table.tsx(50C), error-state.tsx(66C), file-utils.ts(95s), file.tsx(212C), follow-up-suggestions.aui.tsx(78C), image-gallery-dialog.tsx(177C), image-gallery.tsx(209C), image-preview.tsx(110C), image-utils.ts(109s), image-zoom.tsx(157C), image.tsx(242C), markdown-text.tsx(114C), media-hooks.ts(63s), media-player.tsx(2s), option-list-rows.tsx(181C), option-list-selection.ts(87s), option-list-types.ts(39s), option-list-views.tsx(188C), option-list.tsx(77C), reasoning.aui.tsx(93C), reasoning.tsx(228C), receipt-focus.ts(51C), recommendation-card.tsx(110C), reviewable-diff.tsx(76C), suggestions.tsx(56C), surfaces.tsx(135C), task-card.tsx(257C), thread-assistant.tsx(286C), thread-composer.tsx(191C), thread-context.tsx(86C), thread-spoken.tsx(96C), thread-user.tsx(160C), thread.aui.tsx(262C), timeline.tsx(120C), todo-list.parts.tsx(87s), todo-list.tsx(62C), tool-call.tsx(96C), tool-error.tsx(105C), tool-fallback-approval-hooks.ts(186C), tool-fallback-approval-model.ts(122s), tool-fallback-approval-views.tsx(251C), tool-fallback-approval.tsx(203C), tool-fallback-parts.tsx(127C), tool-fallback-questions.tsx(196C), tool-fallback-receipt.tsx(86C), tool-fallback-root.tsx(176C), tool-fallback.aui.tsx(133C), tool-group.aui.tsx(198C), tooltip-icon-button.tsx(48C), use-pinned-scroll.ts(44s), video-player.tsx(101C)

**assistant-ui/utils/** 3 files, 134 lines, 0 client
href.ts(94s), range.ts(31s), useIsomorphicLayoutEffect.ts(9s)

**connect/** 13 files, 545 lines, 3 client
AgentKeyForm.tsx(25C), AgentKeyTable.tsx(42s+A), ConnectBar.tsx(23s), ConnectHelp.tsx(14s+L), ConnectSession.tsx(26C), ConnectSteps.tsx(81s+L), FirstLookTables.tsx(66s), MeasuredBar.tsx(38C+N), RepositoryOffers.tsx(82s+A), RiskAreaList.tsx(36s+L), SessionsTable.tsx(73s), SwitchOnBar.tsx(38s+L), marks.ts(1s)

**connections/** 1 files, 62 lines, 0 client
ConnectionsTable.tsx(62s+A)

**conversation/** 6 files, 267 lines, 4 client
ConversationView.tsx(26C), StartConversation.tsx(34C+N), conversation-adapter.ts(86s), conversation-api.ts(60s), tool-ui.tsx(20C), useConversationRuntime.ts(41C)

**factory/** 30 files, 1366 lines, 14 client
BandCards.tsx(22C), CardBadge.tsx(31s), CardMenu.tsx(30C), CardProgress.tsx(19s), EmptyLane.tsx(26C), FactoryBoard.tsx(100s), FactorySections.tsx(68s+L), FilterPopover.tsx(68C+LN), FilterRow.tsx(94s+L), ForgeHoldBanner.tsx(27C+N), HeldCard.tsx(21s), HoldStrip.tsx(74s+L), LaneMoreButton.tsx(25C), ParentBands.tsx(114s+L), RelationScope.tsx(87C), RestartButton.tsx(26C+A), SomedayLine.tsx(19s), SortableCards.tsx(47C), SortableItem.tsx(40C), StageColumn.tsx(70s+L), TicketCard.tsx(59s+L), board-dnd.tsx(97C), card-caption.ts(48s), card-controls.tsx(40C), lane-count.ts(18s), lane-items.tsx(12s), lane-style.ts(1s), sort-announcements.ts(3s), useLaneMore.ts(40C+A), useOrder.ts(40C+NA)

**gateway/** 2 files, 75 lines, 0 client
GatewayStatus.tsx(15s), PricesStatus.tsx(60s+A)

**inbox/** 15 files, 879 lines, 15 client
DecisionCard.tsx(169C), DecisionParts.tsx(86C), DecisionToolUI.tsx(35C), FactoryMessage.tsx(19C), InboxList.tsx(102C+LN), InboxThread.tsx(80C), IntentToolUI.tsx(20C), ProposalToolUI.tsx(84C), Receipt.tsx(26C+L), use-inbox-keys.ts(38C), use-outbox.ts(57C+NA), use-paged-rows.ts(17C+A), use-pending-decisions.ts(92C), use-sticky-top.ts(25C), use-ticket-decisions.ts(29C+NA)

**inbox/brief/** 5 files, 595 lines, 5 client
AskCard.tsx(136C), BriefAskToolUI.tsx(10C), BriefDocument.tsx(198C), RefineToolUI.tsx(131C+L), brief-chat.ts(120C+NA)

**insights/** 5 files, 400 lines, 0 client
CostTables.tsx(89s+L), Filters.tsx(44s+L), ModelCost.tsx(176s), SummaryRow.tsx(38s), TimeBars.tsx(53s)

**memory/** 11 files, 671 lines, 5 client
MemoryEditor.tsx(105C+NA), MemoryFooter.tsx(43s), MemoryPreview.tsx(13C), MemorySide.tsx(39s), MemoryToolbar.tsx(76C), MemoryVersions.tsx(50C), RepoFiles.tsx(41s), ScopeSelect.tsx(21C+N), editor-commands.ts(150s), editor-decorations.ts(109s), editor-view.ts(24s)

**models/** 1 files, 64 lines, 0 client
ModelSections.tsx(64s)

**people/** 4 files, 238 lines, 0 client
PeopleTable.tsx(114s), PersonActions.tsx(114s+A), labels.ts(5s), types.ts(5s)

**product/** 13 files, 797 lines, 2 client
AlertsSection.tsx(50s+A), Editable.tsx(6s), GatesSection.tsx(70s+A), IntakeSection.tsx(73s+A), MirrorState.tsx(24s), ProductStateForm.tsx(15s+A), ProofSection.tsx(74s+A), ReadinessActions.tsx(108C+A), ReadinessSection.tsx(138s+L), ReleasesSection.tsx(59s+A), RemoveDoc.tsx(12s+A), RepositorySection.tsx(133s+LA), RiskAreaPicks.tsx(35C)

**releases/** 10 files, 550 lines, 0 client
NoteForm.tsx(69s), NoteRow.tsx(50s+A), PastVersions.tsx(47s), ProductPicker.tsx(17s), ReadyList.tsx(53s), ReleaseControl.tsx(124s), ReleaseNotes.tsx(95s+A), ReleaseSection.tsx(16s+A), ReleasesCheck.tsx(36s), ReleasesNow.tsx(43s)

**request/** 18 files, 1043 lines, 9 client
CommentFiles.tsx(22s), CommentList.tsx(56C), FirstVisit.tsx(35s+L), NewRequest.tsx(156C), NotWhatIAsked.tsx(21C), NowBox.tsx(34s), ProductSwitcher.tsx(45C+A), RequestAbout.tsx(45s), RequestCard.tsx(136C), RequestComposer.tsx(46C+NA), RequestFilters.tsx(34s+L), RequestQuestions.tsx(60C), RequestRows.tsx(79s+L), RequestTimeline.tsx(110s), RequestsMore.tsx(38C), comment-field.ts(1s), request-api.ts(35s), useRequestSession.ts(90C)

**retro/** 13 files, 668 lines, 10 client
OutcomeChange.tsx(47C), OutcomeDocuments.tsx(42C), OutcomeTickets.tsx(50C), Preparing.tsx(13C), PreparingOpening.tsx(42C+NA), ProposalCard.tsx(70C+LNA), RangeFields.tsx(34s), RetroFigures.tsx(89C), RetroOutcome.tsx(75C), RetroThread.tsx(71C+NA), StartButton.tsx(14C), StartForm.tsx(71s+LA), retro-adapter.ts(50s)

**stage/** 10 files, 762 lines, 4 client
BackToBrief.tsx(63C+A), Handoff.tsx(18s), RunGroup.tsx(109s), StageAside.tsx(166s), StageView.tsx(129s), SteerBox.tsx(45C+A), StepRow.tsx(127s), StopRun.tsx(26C+A), Ticking.tsx(14C), Timeline.tsx(65s)

**ticket/** 48 files, 2875 lines, 21 client
ActivityList.tsx(79s), BeforeAfter.tsx(46C), BlockedChip.tsx(8s), ChatTabBody.tsx(108s+L), ChecksPanel.tsx(83C), CommentRuntime.tsx(30C), DecisionComment.tsx(69s), DecisionForm.tsx(135C+A), Decisions.tsx(28s), DecisionsSoFar.tsx(20s), DiffBlock.tsx(31s), DropTicket.tsx(135C+A), ForgeLink.tsx(16s), HtmlStage.tsx(44C), ImageGallery.tsx(48C), ImageViewer.tsx(93C), IntakeView.tsx(62s), MermaidBlock.tsx(54C), OpenDecisionChip.tsx(53C), PinnableStage.tsx(101C), Positions.tsx(48s+L), ProposedRelations.tsx(29s), QuestionFacts.tsx(68s), RefChip.tsx(23C), RelationRow.tsx(33C), RelationsBox.tsx(222C+A), RestoreControl.tsx(44C+A), ResultDocument.tsx(142C), ResultExceptions.tsx(37s), RunLink.tsx(9s+L), Section.tsx(29s), SideColumn.tsx(138s), StageStepper.tsx(113s+L), StagingNow.tsx(20s), StatusBlock.tsx(82s), Terminal.tsx(53C), TicketConversation.tsx(179C), TicketHeader.tsx(100s), TicketHistory.tsx(16s), TimeCost.tsx(34s), ViewerBar.tsx(47s), ViewerPicture.tsx(55s), dropped-relations.ts(4C), image-ref.ts(3s), mockup-doc.ts(5s), use-chat-height.ts(27C), use-html.ts(21C), useComment.ts(51s)

**ui/** 35 files, 2855 lines, 23 client
alert.tsx(65s), avatar.tsx(108C), badge.tsx(54s), breadcrumb.tsx(108s), button.tsx(64s), card.tsx(97s), checkbox.tsx(18s), command.tsx(188C), dialog.tsx(158C), dropdown-menu.tsx(256C), form.tsx(167C), hover-card.tsx(43C), input.tsx(20s), label.tsx(23C), native-select.tsx(61s), popover.tsx(88C), radio.tsx(13s), resizable.tsx(52C), scroll-area.tsx(57C), select.tsx(189C), separator.tsx(27C), sheet.tsx(142C), sidebar-context.tsx(20C), sidebar-cookie.ts(1s), sidebar-menu.tsx(132C), sidebar.tsx(204C), skeleton.tsx(18s), sonner.tsx(41C), switch.tsx(34C), table.tsx(115C), tabs.tsx(90C), textarea.tsx(17s), toggle-group.tsx(83C), toggle.tsx(46C), tooltip.tsx(56C)
