# Design: JSON API contract and SPA route table

Binding input: `port/DECISIONS.md` ("API and UI"). Sources: `port/spec/{ui-pages-actions,ui-components,views,lib-auth-api}.md`, `port/research/spa-frontend.md`, TypeScript under `apps/server/src`.
Path shorthand in "Origin" and "Mirrors": `(shell)/…`, `lib/…`, `components/…`, `login/…`, `auth/…` are relative to `apps/server/src/app/(app)/`; `core/…`, `src/lib/…`, `api/…`, `mcp/…` are relative to `apps/server/src/` (`api/` = `app/api/`, `mcp/` = `app/mcp/`).

## 1. Conventions

### 1.1 Transport

| Topic | Rule |
|---|---|
| Namespaces | `/api/*` JSON API; `/auth/oidc/*` redirects; `/mcp` JSON-RPC; `/assets/*` static with real 404; every other path serves `index.html` with 200 |
| Unknown `/api/*` | 404, empty body, never `index.html` |
| Request body | `application/json` on every `POST` that has a body. Raw bytes only on `POST /api/conversations/{id}/files` and `PUT /api/attachments/upload/{token}` (as today; no multipart exists) |
| Response body | `application/json; charset=utf-8`, `Cache-Control: no-store`; file routes answer bytes with the headers of 1.6 |
| Field names | camelCase (`#[serde(rename_all = "camelCase")]`), same names as the TypeScript types |
| Ids | `i64`, JSON number |
| Timestamps | `DateTime<Utc>` as ISO 8601 with milliseconds and `Z` (`2026-11-19T10:00:00.000Z`); `core/views/run-feed.ts` sorts them as strings. TS fields typed `Date` become `string` (marked "Date to string" in section 3) |
| Optional values | `Option<T>` serialises as `T \| null`, always present. Fields written `name?` in section 3 are omitted when absent (`skip_serializing_if` + `#[ts(optional)]`): only in result shapes and request bodies |
| Maps | `Map<K,V>` in TS becomes a JSON object with string keys |
| Types | Rust structs derive `ts_rs::TS`; `cargo test` writes `web/src/api/types/`; CI fails on a diff |
| CSRF | Session cookie `SameSite=Lax`. Every `POST`/`PUT`/`DELETE` under `/api` that authenticates by cookie: `Origin` must equal `PUBLIC_URL` origin, else 404 empty; content type must be `application/json`, else 415 `{error}` (exempt: the raw upload `POST /api/conversations/{id}/files`, `Origin` still checked). Routes authenticated by token, signature or bearer (rows 46, 48, 49, 122 to 125) are exempt |
| Liveness | `GET /api/changes` polled every 5000 ms by `AutoRefresh`; no SSE |
| Session cookie | `bauherr-session`, opaque token, sha256 stored in `sessions`, `HttpOnly`, `SameSite=Lax`, `Secure` iff `PUBLIC_URL` is https, `Path=/`, `Max-Age=1209600` |

### 1.2 Status codes

| Status | When | Body |
|---|---|---|
| 200 | Read ok. Action ok, or action refused with a sentence the UI shows (`ActionResult`, `FormState`) | DTO |
| 201 | Creates of the existing REST routes (conversation, message, file, request draft, run upload) | `IdResult`, `StoredFile`, `UploadReceipt` |
| 202 | Webhook delivery accepted (empty); alert accepted (`AlertResult`) | see row |
| 204 | Action with nothing to return (logout, login, select Workspace, choose request Product, undo note) | empty |
| 302 | OIDC start and callback | none |
| 400 | Existing REST routes: body not JSON or schema-invalid (sentences kept: `Send a title.`, `Send the product.`, `Send an action.`, `Send the text and the attached file ids.`); `/api/changes` unknown table; `RequestError`; empty upload | `ApiErrorBody` |
| 401 | No valid session on a session route | `{"error":"Sign in first."}`; `/api/changes`: `{"error":"unauthorized"}` (also for a Product owner); wrong password: `ApiErrorBody`; hooks: empty; `/mcp`: JSON-RPC error `-32001` + `WWW-Authenticate: Bearer` |
| 404 | No access: wrong role, resource of another Workspace, unassigned Product, archived Workspace. Unknown or non-integer id. Schema-invalid input of a typed action (today `notFound()`). Typed action without a current Workspace. OIDC route while OIDC is off. CSRF origin mismatch. Alert route with unknown product, setting off or wrong secret | empty |
| 403 | Never | none |
| 405 | `GET`/`DELETE /mcp` | empty |
| 409, 410, 413, 415 | Upload refusals (`UploadRefused` status and sentence kept) | `ApiErrorBody` |
| 429 | Login queue or IP limit (same sentence as a wrong password); alerts per minute (`Retry-After: 60`) | `ApiErrorBody` / empty |
| 500 | Unexpected error | `{"error":"Something went wrong."}` |
| 502 | Model or forge write failed (`ModelUnavailable`, `WriteError`) on rows 40, 66, 70, 123 | `ApiErrorBody` |
| 503 | Health: a schedule is stale | `HealthBody` |

### 1.3 Result shapes

| Shape | Fields | Rule |
|---|---|---|
| `ApiErrorBody` | `error: string` | Body of every 4xx/5xx that carries text |
| `ActionResult` | `error?: string` | Typed actions. HTTP 200 for ok (`{}`) and for a domain refusal (`{error}`); sentences are the TS ones (`STALE_SENTENCE`, `DecisionError.message`, …) |
| `FormState` | `saved?: boolean`, `error?: string`, `fields?: Record<string,string>`, `notice?: string`, `redirect?: string` | Settings forms. Ok: `{saved:true, notice?}`. Refusal: `{error}`. Field errors: `{fields, error}` with `error` = `1 field needs attention` or `N fields need attention`; field keys are the form field names (renames kept: `budgetUsd30d`, `budgetTokens30d` to `budgetAmount`). `redirect` is new: replaces `redirect()` inside an action (rows 104, 105, 119) |
| Shown-once secrets | `FormState.notice` | Temporary password (`Temporary password (shown once): <pw>`), agent key, personal key, webhook secret, alert secret. Returned once, never readable again, never stored by the SPA |
| Form request body | JSON object keyed by the former `FormData` field names | Every value is the raw string the form holds; a repeated field is `string[]`; a checked checkbox is `"on"`, an unchecked one is absent. The server parses and validates, so messages like `Enter a whole number from {min} to {max}.` stay. Resource ids move into the path |
| No current Workspace | workspace-scoped endpoint | Reads and typed actions: 404 (the SPA does not call them: page loaders test `Me.current` first). Form actions: 200 `{error:"No Workspace selected."}`. Exceptions that answer without a Workspace: rows 6, 72, 74, 82, 92, 93, 120 |

### 1.4 Paging

| List | Endpoint row | First page | `limit` | Cursor type | Order |
|---|---|---|---|---|---|
| Board lane | 9 | 30 (`LANE_PAGE`) inside row 8 | 1..1000, default 30 | `LaneCursor {rank, enteredAt, id}` | `rank, entered_at, id` |
| Inbox group `you` | 12 | 50 (`INBOX_PAGE`) inside row 11 | 1..1000, default 50 | `InboxCursor {updatedAt, id, blocked}` | `blocked, at DESC, id DESC` |
| Requests | 32 | 50 (`REQUEST_PAGE`) inside row 31 | 1..1000, default 50 | `RequestCursor {changedAt, id}` | `changed_at DESC, id DESC` |

| Parameter | Rule |
|---|---|
| `limit` | Query, integer 1..1000 (`MAX_WINDOW`); out of range answers 404 |
| `cursor` | Query, URL-encoded JSON of the cursor object the previous response returned; malformed answers 404 |
| Response `cursor` | Non-null only when the page is full (`items.length === limit`); timestamps truncated to milliseconds so they round-trip |
| Window refetch | `useChunks` refetches one chunk of `min(loaded, 1000)` after a refresh: same endpoint, larger `limit` |

### 1.5 Upload and text limits

| Limit | Value | Route rows | Refusal |
|---|---|---|---|
| Conversation file | 10 MiB (`FILE_MAX_BYTES`) | 44 | 413 `The file is larger than 10 MB: shrink it.` |
| Conversation file types | PNG, JPEG, WebP (magic bytes), PDF (`%PDF-`), `text/plain`, `text/markdown`, `text/csv` (valid UTF-8, no NUL) | 44 | 415 `Only images (PNG, JPEG, WebP), PDF and text files can be attached.`; empty body 400 |
| File name | header `X-File-Name`, URI-decoded, cut to 200, default `file` | 44 | none |
| Run image | 2 MiB (`IMAGE_MAX_BYTES`); PNG, JPEG, WebP by magic bytes | 46 | 413 `The image is larger than 2 MB: shrink it.` |
| HTML mockup | 1 MiB; starts `<!doctype html` or `<html`, valid UTF-8; kind `mockup` only | 46 | type refusal |
| Images per run / per record | 12 / 30 | 46 | `UploadRefused` |
| Upload token | 64 hex, one use, 10 min | 46 | 404 unknown, 409 used, 410 expired, 409 lease lost, 400 empty |
| Webhook body | 5 MiB (`MAX_BODY_BYTES`) | 122 | 413 empty |
| Alert body | 256 KiB (`MAX_ALERT_BYTES`) | 123 | 413 |
| JSON body (default) | 1 MiB (`DefaultBodyLimit`) | all other `POST` | 413 |
| Message text | 10 000 chars (`MESSAGE_TEXT_MAX`) | 25, 27, 37, 40, 43 | 404 (typed actions) / sentence |
| Files per message | 10 (`MESSAGE_FILES_MAX`) | 37, 40, 43 | sentence |
| Note, archive reason | 1000 chars (`NOTE_MAX`) | 16 to 18 | 404 |
| Conversation title | 1..200 | 41 | 400 `Send a title.` |
| Relation search query | 200 | 24 | 404 |

### 1.6 File response headers

| Route row | Headers |
|---|---|
| 47 | `Content-Type`, `Content-Length`, `X-Content-Type-Options: nosniff`, `Content-Disposition: inline`, `Cache-Control: private, max-age=3600`; HTML adds `Content-Security-Policy: sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:` (`MOCKUP_POLICY`) |
| 45 | nosniff, `Content-Security-Policy: sandbox; default-src 'none'; img-src 'self'`, `Content-Disposition: inline`, `Cache-Control: private, max-age=3600` |
| 48 | as 45, but `Content-Disposition: inline` only for `image/*`, else `attachment` |
| 49 | as 47 (`MOCKUP_POLICY` for HTML, else the policy of 45) |

### 1.7 Extractors

| Extractor | Credential | Checks, in order | Failure | Carries | TS origin |
|---|---|---|---|---|---|
| `Session` | Cookie `bauherr-session` | Token hash found in `sessions`; not expired; account exists; account not locked (`lock_until > now`) | 401 `Sign in first.` | account (id, email, role, github login) | `lib/session.ts#requirePerson`, `src/lib/oidc-session.ts` |
| `ProductOwner` | `Session` | Role is `product-owner`, `bauherr` or `admin` (`isProductOwner \|\| isBauherr`). Guard of the Product-owner area; the handler then calls a scoped loader (`may_open_request`, `grant_request`, `grant_new_request`, `grant_conversation(files)`) | 404 | account; `workspaces_of` (live; Admin all; member Workspaces; a Product owner only Workspaces with an assignment); current Workspace option | `lib/session.ts#currentPersonWorkspace`, `lib/requests.ts#requireRequestsReader` |
| `Bauherr` | `Session` | Role `admin` or `bauherr` (a Product owner is refused) | 404 | account; `workspaces_of`; current Workspace option; `person {id, role, workspaceIds:[current], name}` | `lib/session.ts#requireBauherr`, `#currentWorkspace` |
| `Admin` | `Bauherr` | Role `admin` | 404 | as `Bauherr` | `components/AdminOnly.tsx`, `lib/settings-admin.ts#only` |
| `AgentKey` | `Authorization: Bearer bha_<64 hex>` | sha256 found in `agent_keys`; not revoked; owner exists, not locked, `isBauherr`, member of the key's Workspace (`mayWorkIn`); Workspace not archived; sets `last_used_at` | 401 JSON-RPC `-32001` | key id, Workspace, owner | `src/lib/api-key.ts#resolveAgentKey`, `mcp/route.ts#authenticate` |
| `AgentKey` fallback on `/mcp` | `Authorization: Bearer <personal key>` | Not an agent key: sha256 found as personal API key; account not locked. Gives the `person` context (tool `decide` only) | 401 JSON-RPC `-32001` | `person {id, role, workspaceIds}` | `mcp/route.ts#authenticate` step 2 |

| Scoped loader (called by handlers) | Rule | Failure | TS origin |
|---|---|---|---|
| `in_workspace` | Current Workspace exists | 404 (forms: `No Workspace selected.`) | `lib/action-context.ts#inWorkspace`, `lib/retro-wiring.ts#held` |
| `record_in_workspace(id)` | Record exists and `workspace_id` = current Workspace (also for an Admin) | 404 | `(shell)/tickets/run-actions.ts#allowed`, `core/record/errors#RecordNotFound` |
| `may_decide` | `isBauherr` and current Workspace in `workspaceIds` | 404 | `core/decide.ts#mayDecide` |
| `product_in_workspace(id)` | Product row in the current Workspace | 404 (forms: `Not in this Workspace`) | `src/lib/settings-guards.ts#assertInWorkspace`, `core/views/product-settings.ts` |
| `may_open_request(scope)` | Product owner: assignment for `scope.workspace` with scope `workspace` or the product listed. Else `isBauherr` and `mayWorkIn(workspace)` | 404 | `core/views/request-access.ts#mayOpenRequest` |
| `grant_workspace(asked)` | Workspace = body `workspace`, else cookie, else first; caller not Product owner, `isBauherr`, member | 401 / 404 | `lib/conversation-access.ts#grantWorkspace` |
| `grant_conversation(id, all)` | Conversation exists; caller `mayUse` its Workspace | 401 / 404 | `lib/conversation-access.ts#grantConversation` |
| `grant_conversation(id, files)` | As `all`, plus: a Product owner is allowed iff the conversation is the request conversation of a record they may open | 401 / 404 | `#grantConversation`, `#mayUseFiles` |
| `grant_new_request(asked, product)` | Workspace in `workspaces_of` and `may_open_request({workspace, product})` | 401 / 404 | `#grantNewRequest` |
| `grant_request(id)` | Draft of conversation `id` exists; its Workspace in `workspaces_of`; `may_open_request` | 401 / 404 | `#grantRequest` |
| Route tokens | Upload token (row 46), HMAC over `request-file:<conv>:<file>` and the picture string with `SECRET_KEY` (rows 48, 49), forge signature (row 122), alert bearer secret (row 123); all compared in constant time | per row | `lib-auth-api.md` 2.4 |

### 1.8 Workspace selection (kept as today)

| Source | Used by | Rule |
|---|---|---|
| Cookie `bauherr-ws` = Workspace slug | `Bauherr`, `Admin`, `ProductOwner`, `GET /api/changes` | Current = the Workspace in `workspaces_of` whose slug matches, else the first by name, else none. `Path=/`, `SameSite=Lax`, `Max-Age=31536000`, not `HttpOnly` |
| `POST /api/workspace/select` | Sidebar switcher | Writes the cookie only when the slug is in `workspaces_of`; always 204 |
| Body field `workspace` (id) | `POST /api/conversations`, `POST /api/requests` | Overrides the cookie (`chosenWorkspace`) |
| Path-derived | Rows 35 to 37 (record to `requestScope`), 39, 40 (draft), 42 to 45 (conversation), 47 (image) | The Workspace of the resource; the cookie is ignored |
| Cookie `bauherr-request-product` = product id | Rows 31, 34 | Chosen Product = query `product`, else cookie, else first readable. Written by row 33 (`Path=/`, `Lax`, `Max-Age=31536000`) |
| Agent key | `/mcp` | The Workspace bound to the key |
| Query or header | none | Not used; no `X-Workspace` header is introduced |

### 1.9 Code that stays TypeScript in the browser (API returns raw views)

| Builder | File | Fed by row |
|---|---|---|
| `rowOf`, `pagingOf`, `mergeRows`, `neighbour` | `lib/inbox-entries.ts` | 11, 12 |
| `countShows`, `whoOf`, `isDimmed`, `filterHref`, `workerOf` | `lib/factory.ts` | 8 |
| `blockingFirst`, `forView`, `groupsByParent`, `rolesOf`, `parseView` | `lib/board-relations.ts` | 8, 9 |
| `itemOf` and `TicketCard` rendering | `components/factory/lane-items.tsx` | 9 |
| `threadOf`, `decisionOf`, `briefOf` | `lib/inbox-thread.ts`, `lib/inbox-decision.ts`, `lib/inbox-brief.ts` | 13, 14 |
| `resultModelOf` | `lib/ticket-result.ts` | 13 |
| `selectStage`, `waitingStage`, `showsPanel`, `panelTab`, `stageHref`, `waitingTab` | `lib/stage.ts`, `lib/ticket.ts` | 13 |
| `feedOfStage`, `isLive` | `core/views/run-feed.ts` (TS copy kept in `web/`) | 13 |
| `scopeOptions`, version labels (`who`, `rowsOf`, `lastChange`) | `lib/memory-scope.ts`, `(shell)/memory/page.tsx` | 51 |
| `phaseOf`, `stepState` | `lib/connect-phase.ts` | 81 |
| `budgetBadge`, `forgeBudget` | `(shell)/settings/health/page.tsx` | 77 |
| `chipOf`, request row words | `lib/request-words.ts` | 31, 35 |
| `RequestRow` rendering | `components/request/RequestRows.tsx` | 32 |

## 2. Endpoints

Columns: extractor per 1.7; request and response names per section 3 (`-` = none); module = handler module `api::<name>`, then the module of `DECISIONS.md` that owns the logic.

### 2.1 Auth and shell

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 1 | GET | `/api/auth/config` | none | - | `LoginConfig` | `api::auth`, `auth` | `login/page.tsx` (`getPerson`, `oidcEnabled`, `oidcDisplayName`) |
| 2 | POST | `/api/auth/login` | none | `LoginRequest` | 204 + `Set-Cookie`; 401 / 429 `ApiErrorBody` | `api::auth`, `auth` | action `lib/actions.ts#login`; REST `POST /api/bauherren/login` (path dropped) |
| 3 | POST | `/api/auth/logout` | `Session` | - | 204, cookie cleared | `api::auth`, `auth` | action `lib/actions.ts#logout` |
| 4 | GET | `/auth/oidc/login` | none | - | 302 to the IdP, sets `bauherr-oidc`; 404 when OIDC is off; error: 302 `/login?error=oidc` | `api::auth`, `auth` | `auth/oidc/login/route.ts` |
| 5 | GET | `/auth/oidc/callback` | none | query `code`, `state` | 302 `/` + session cookie; failure 302 `/login?error=oidc\|oidc-link\|oidc-role` | `api::auth`, `auth` | `auth/oidc/callback/route.ts`, `auth/oidc/callback/account.ts` |
| 6 | GET | `/api/me` | `Session` | - | `Me` | `api::me`, `auth` + `views` | `(shell)/layout.tsx`; `(shell)/settings/layout.tsx`; `(shell)/settings/profile/page.tsx`; `(shell)/conversations/page.tsx` |
| 7 | POST | `/api/workspace/select` | `Bauherr` | `SelectWorkspaceRequest` | 204 + `Set-Cookie bauherr-ws` | `api::me`, `auth` | action `lib/actions.ts#selectWorkspace` |

### 2.2 Board and inbox

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 8 | GET | `/api/board` | `Bauherr` | `BoardQuery` | `FactoryView` | `api::board`, `views` + `forge_io` (limits) | `(shell)/page.tsx` (`lib/factory.ts#loadFactory`, `core/forge/limits#activeHolds`) |
| 9 | GET | `/api/board/lanes/{stage}` | `Bauherr` | `LaneQuery` | `LaneChunk` | `api::board`, `views` | action `(shell)/lane-actions.tsx#moreCards` |
| 10 | POST | `/api/board/move` | `Bauherr` | `MoveCardRequest` | `MoveCardResult` | `api::board`, `views` (reorder) + `store` | action `(shell)/actions.ts#moveCard` |
| 11 | GET | `/api/inbox` | `Bauherr` | - | `InboxView` | `api::inbox`, `views` | `(shell)/inbox/page.tsx` (`core/views/inbox#loadInbox`) |
| 12 | GET | `/api/inbox/more` | `Bauherr` | `PageQuery` | `InboxMore` | `api::inbox`, `views` | action `(shell)/inbox/actions.ts#moreInbox` |

### 2.3 Tickets and runs

All ticket rows add `record_in_workspace(id)` and `may_decide`.

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 13 | GET | `/api/tickets/{id}` | `Bauherr` | - | `TicketPage` | `api::tickets`, `views` + `steer` + `conversations` | `(shell)/tickets/[id]/page.tsx`; `components/ticket/ChatTabBody.tsx` (steer messages, built shape) |
| 14 | GET | `/api/refs` | `Bauherr` | - | `TicketRefsView` | `api::tickets`, `views` | `lib/refs.ts#ticketRefs` (`components/TicketRef.tsx`, `components/RefText.tsx`, `components/ticket/ChatTabBody.tsx`) |
| 15 | POST | `/api/tickets/{id}/decide` | `Bauherr` | `DecideRequest` | `ActionResult` | `api::tickets`, `engine` | action `(shell)/tickets/actions.ts#decideTicket` |
| 16 | POST | `/api/tickets/{id}/archive` | `Bauherr` | `ArchiveRequest` | `ActionResult` | `api::tickets`, `engine` | action `(shell)/tickets/archive-actions.ts#archiveTicket` |
| 17 | POST | `/api/tickets/{id}/discard` | `Bauherr` | `ArchiveRequest` | `ActionResult` | `api::tickets`, `engine` | action `…#discardTicket` |
| 18 | POST | `/api/tickets/{id}/restore` | `Bauherr` | `ArchiveRequest` | `ActionResult` | `api::tickets`, `engine` | action `…#restoreTicket` |
| 19 | POST | `/api/tickets/{id}/refine/answer` | `Bauherr` | `AnswerRequest` | `RefineResult` | `api::tickets`, `refine` + `engine` | action `(shell)/tickets/refine-actions.ts#answerBriefQuestion` |
| 20 | POST | `/api/tickets/{id}/refine/pin` | `Bauherr` | `PinRequest` | `RefineResult` | `api::tickets`, `refine` + `engine` | action `…#commentOnMockup` |
| 21 | POST | `/api/tickets/{id}/refine/retry` | `Bauherr` | `RetryRequest` | `RefineResult` | `api::tickets`, `refine` + `engine` | action `…#retryRefinement` |
| 22 | POST | `/api/tickets/{id}/relations` | `Bauherr` | `RelationRequest` | `ActionResult` | `api::tickets`, `relations` + `forge_io` (writer) | action `(shell)/tickets/relation-actions.ts#addTicketRelation` |
| 23 | POST | `/api/tickets/{id}/relations/remove` | `Bauherr` | `RelationRequest` | `ActionResult` | `api::tickets`, `relations` + `forge_io` (writer) | action `…#removeTicketRelation` |
| 24 | GET | `/api/tickets/{id}/relations/candidates` | `Bauherr` | `CandidateQuery` | `Candidate[]` | `api::tickets`, `views` | action `…#searchRelationCandidates` |
| 25 | POST | `/api/tickets/{id}/steer` | `Bauherr` | `TextRequest` | `SteerResult` | `api::tickets`, `steer` | action `(shell)/inbox/steer.ts#steerTicket` |
| 26 | POST | `/api/tickets/{id}/steer/undone` | `Bauherr` | - | 204 | `api::tickets`, `steer` + `conversations` | action `(shell)/inbox/steer.ts#noteUndone` |
| 27 | POST | `/api/tickets/{id}/run/steer` | `Bauherr` | `TextRequest` | `ActionResult` | `api::tickets`, `requests` (comments) | action `(shell)/tickets/run-actions.ts#steerRun` |
| 28 | POST | `/api/tickets/{id}/run/stop` | `Bauherr` | - | `ActionResult` | `api::tickets`, `engine` | action `…#stopTicketRun` |
| 29 | POST | `/api/tickets/{id}/run/restart` | `Bauherr` | - | `ActionResult` | `api::tickets`, `engine` | action `…#restartTicketRun` |
| 30 | GET | `/api/runs/{id}` | `Bauherr` | - | `RunTarget` | `api::tickets`, `views` | `(shell)/runs/[id]/page.tsx` (`core/views/run#runPage`, redirect only) |

### 2.4 Requests (Product-owner area)

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 31 | GET | `/api/requests` | `ProductOwner` | `RequestsQuery` | `RequestsView` | `api::requests`, `requests` + `views` | `(shell)/requests/page.tsx` (`lib/requests.ts`) |
| 32 | GET | `/api/requests/more` | `ProductOwner` + product in `readableProducts` | `RequestsMoreQuery` | `RequestsMore` | `api::requests`, `views` | action `(shell)/requests/more-actions.tsx#moreRequests` |
| 33 | POST | `/api/requests/product` | `ProductOwner` + product in `readableProducts` | `ChooseProductRequest` | 204 + `Set-Cookie bauherr-request-product` | `api::requests`, `requests` | action `(shell)/requests/actions.ts#chooseRequestProduct` |
| 34 | GET | `/api/requests/new` | `ProductOwner` | `NewRequestQuery` | `NewRequestView` | `api::requests`, `requests` + `conversations` | `(shell)/requests/new/page.tsx` |
| 35 | GET | `/api/requests/records/{recordId}` | `ProductOwner` + `may_open_request` | - | `RequestStory` | `api::requests`, `views` | `(shell)/requests/[id]/layout.tsx`, `page.tsx` (`core/views/request-story#requestStory`) |
| 36 | POST | `/api/requests/records/{recordId}/conversation` | `ProductOwner` + `may_open_request` | - | `IdResult` (200) | `api::requests`, `requests` | action `(shell)/requests/actions.ts#startRequestConversation` |
| 37 | POST | `/api/requests/records/{recordId}/comments` | `ProductOwner` + `may_open_request` | `CommentRequest` | `ActionResult` | `api::requests`, `requests` + `forge_io` (writer) | action `…#commentOnRequestAction` |
| 38 | POST | `/api/requests` | `Session` + `grant_new_request` | `NewDraftRequest` | 201 `IdResult` | `api::requests`, `requests` + `conversations` | REST `api/requests/route.ts` (unchanged) |
| 39 | GET | `/api/requests/{id}` | `Session` + `grant_request` | - | `RequestState` | `api::requests`, `requests` | REST `api/requests/[id]/route.ts` GET (unchanged) |
| 40 | POST | `/api/requests/{id}` | `Session` + `grant_request` | `RequestAction` | `RequestState`; 400 / 502 `ApiErrorBody` | `api::requests`, `requests` + `intake` | REST `api/requests/[id]/route.ts` POST (unchanged) |

### 2.5 Conversations

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 41 | POST | `/api/conversations` | `Session` + `grant_workspace` | `NewConversationRequest` | 201 `IdResult` | `api::conversations`, `conversations` | REST `api/conversations/route.ts` (unchanged) |
| 42 | GET | `/api/conversations/{id}` | `Session` + `grant_conversation(all)` | - | `Messages` | `api::conversations`, `conversations` | REST `api/conversations/[id]/route.ts` GET (unchanged); loader of `(shell)/conversations/[id]/page.tsx` |
| 43 | POST | `/api/conversations/{id}` | `Session` + `grant_conversation(all)` | `NewMessageRequest` | 201 `IdResult` | `api::conversations`, `conversations` | REST `api/conversations/[id]/route.ts` POST (unchanged) |
| 44 | POST | `/api/conversations/{id}/files` | `Session` + `grant_conversation(files)` | raw bytes, `Content-Type`, `X-File-Name` | 201 `StoredFile` | `api::conversations`, `conversations` | REST `api/conversations/[id]/files/route.ts` (unchanged) |
| 45 | GET | `/api/conversations/{id}/files/{fileId}` | `Session` + `grant_conversation(files)` | - | bytes | `api::conversations`, `conversations` | REST `api/conversations/[id]/files/[fileId]/route.ts` (unchanged) |

### 2.6 Attachments and public files

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 46 | PUT | `/api/attachments/upload/{token}` | none (upload token) | raw bytes | 201 `UploadReceipt` | `api::attachments`, `attachments` | REST `api/attachments/upload/[token]/route.ts` (unchanged) |
| 47 | GET | `/api/attachments/{id}` | `Session`, but a missing session answers 404; Product owner: `may_open_request({workspace, product})` of the image; else member of the image's Workspace | - | bytes | `api::attachments`, `attachments` | REST `api/attachments/[id]/route.ts` (unchanged) |
| 48 | GET | `/api/request-files/{id}/{fileId}/{token}` | none (HMAC) | - | bytes | `api::attachments`, `requests` | REST `api/request-files/[id]/[fileId]/[token]/route.ts` (unchanged) |
| 49 | GET | `/api/request-pictures/{id}/{attachment}/{token}` | none (HMAC) | - | bytes | `api::attachments`, `requests` + `attachments` | REST `api/request-pictures/[id]/[attachment]/[token]/route.ts` (unchanged) |

### 2.7 Insights, memory, retro

Retro rows add `in_workspace`; a retro of another Workspace answers 404 (`RetroNotFound`).

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 50 | GET | `/api/insights` | `Bauherr` | `InsightsQuery` | `InsightsPageView` | `api::insights`, `insights` + `views` | `(shell)/insights/page.tsx` (`core/views/insights-page#insightsPage`, `lib/gateway-ui.ts`) |
| 51 | GET | `/api/memory` | `Bauherr` | `MemoryQuery` | `MemoryView` | `api::memory`, `store` (memory documents) + `views` | `(shell)/memory/page.tsx` |
| 52 | POST | `/api/memory/document` | `Bauherr` (factory scope: role admin inside `saveDocument`) | `SaveDocumentRequest` | `ActionResult` | `api::memory`, `store` (memory documents) | action `(shell)/memory/document-actions.ts#saveDocumentAction` |
| 53 | GET | `/api/retros/start` | `Bauherr` | `RetroStartQuery` | `RetroStartView` | `api::retro`, `retro` + `insights` + `forge_io` (reader, tags) | `(shell)/memory/retro/page.tsx` (`lib/retro-start.ts#startData`) |
| 54 | POST | `/api/retros` | `Bauherr` | `StartRetroRequest` | `StartRetroResult` | `api::retro`, `retro` | action `(shell)/memory/retro/actions.ts#startRetroAction` |
| 55 | GET | `/api/retros/{id}` | `Bauherr` | - | `RetroView` | `api::retro`, `retro` | `(shell)/memory/retro/[id]/page.tsx` |
| 56 | POST | `/api/retros/{id}/opening` | `Bauherr` | - | `ActionResult` | `api::retro`, `retro` | action `…#prepareOpeningAction` |
| 57 | POST | `/api/retros/{id}/messages` | `Bauherr` | `TextRequest` | `ActionResult` | `api::retro`, `retro` | action `…#sendMessageAction` |
| 58 | POST | `/api/retros/{id}/accept` | `Bauherr` | `ProposalRef` | `ActionResult` | `api::retro`, `retro` | action `…#acceptProposalAction` |
| 59 | POST | `/api/retros/{id}/outcome` | `Bauherr` | - | `ActionResult` | `api::retro`, `retro` | action `…#toOutcomeAction` |
| 60 | GET | `/api/retros/{id}/outcome` | `Bauherr` | - | `RetroOutcomeView` | `api::retro`, `retro` + `views` | `(shell)/memory/retro/[id]/outcome/page.tsx` (builds and stores the outcome when missing, as today) |
| 61 | POST | `/api/retros/{id}/outcome/changes/decide` | `Bauherr` | `OutcomeDecideRequest` | `OutcomeResult` | `api::retro`, `retro` | action `…#decideChangeAction` |
| 62 | POST | `/api/retros/{id}/outcome/changes/edit` | `Bauherr` | `OutcomeEditRequest` | `OutcomeResult` | `api::retro`, `retro` | action `…#editChangeAction` |
| 63 | POST | `/api/retros/{id}/outcome/tickets/decide` | `Bauherr` | `OutcomeDecideRequest` | `OutcomeResult` | `api::retro`, `retro` | action `…#decideTicketAction` |
| 64 | POST | `/api/retros/{id}/apply` | `Bauherr` | - | `OutcomeResult` | `api::retro`, `retro` + `forge_io` (writer) | action `…#applyRetroAction` |

### 2.8 Releases

Every write row runs `inProduct`: `in_workspace`, product id integer > 0, `releasesPage(...).product.id === product`, else 404.

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 65 | GET | `/api/releases` | `Bauherr` | `ReleasesQuery` | `ReleasesPageView` | `api::releases`, `releases` + `readiness` | `(shell)/releases/page.tsx` (`core/releases/view#releasesPage`); `components/releases/ReleaseSection.tsx` (`core/releases/panel#releasePanel`) |
| 66 | POST | `/api/releases/{product}/notes/write` | `Bauherr` | - | `ActionResult`; 502 `ApiErrorBody` | `api::releases`, `releases` + `gateway` | action `(shell)/releases/actions.ts#writeNotesAction` |
| 67 | POST | `/api/releases/{product}/notes/edit` | `Bauherr` | `NoteEditRequest` | `ActionResult` | `api::releases`, `releases` | action `…#editNoteAction` |
| 68 | POST | `/api/releases/{product}/notes/add` | `Bauherr` | `NoteAddRequest` | `ActionResult` | `api::releases`, `releases` | action `…#addNoteAction` |
| 69 | POST | `/api/releases/{product}/notes/remove` | `Bauherr` | `NoteRef` | `ActionResult` | `api::releases`, `releases` | action `…#removeNoteAction` |
| 70 | POST | `/api/releases/{product}/start` | `Bauherr` | `ReleaseStartRequest` | `ActionResult` (`error` = `ReleaseRefused` message); 502 `ApiErrorBody` | `api::releases`, `releases` + `forge_io` (writer) + `gateway` | action `…#releaseAction` |
| 71 | POST | `/api/releases/{product}/answer` | `Bauherr` | `ReleaseAnswerRequest` | `ActionResult` | `api::releases`, `releases` | action `…#answerReleaseAction` |

### 2.9 Settings: reads

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 72 | GET | `/api/settings/api-key` | `Bauherr` | - | `ApiKeyView` | `api::settings`, `auth` + `views` (sessions) | `(shell)/settings/api-key/page.tsx` |
| 73 | GET | `/api/settings/audit` | `Admin` | `AuditQuery` | `AuditRow[]` | `api::settings`, `store` | `(shell)/settings/audit/page.tsx` (`lib/settings-diagnostics.ts#loadAudit`) |
| 74 | GET | `/api/settings/people` | `Bauherr` | - | `PeopleView` | `api::settings`, `auth` | `(shell)/settings/bauherren/page.tsx` (`lib/settings-people.ts#loadBauherren`, `lib/settings.ts#loadAssignable`) |
| 75 | GET | `/api/settings/connections` | `Admin` | - | `ConnectionsView` | `api::settings`, `store` + `gateway` (presets) | `(shell)/settings/connections/page.tsx` (`lib/settings.ts#loadConnections`, `lib/webhook.ts#webhookStates`, `connectionPresets`) |
| 76 | GET | `/api/settings/connections/{id}/repositories` | `Admin` + connection in Workspace | - | `RepositoryNames` | `api::settings`, `forge_io` (reader) | action `(shell)/settings/actions.ts#repositoriesOf` |
| 77 | GET | `/api/settings/health` | `Admin` | - | `HealthView` | `api::settings`, `jobs` + `store` + `gateway` | `(shell)/settings/health/page.tsx` (`lib/settings-diagnostics.ts#loadHealth`, `lib/settings.ts#loadWorkspaceSettings`) |
| 78 | GET | `/api/settings/models` | `Admin` | - | `ModelsView` | `api::settings`, `gateway` | `(shell)/settings/models/page.tsx` (`loadWorkspaceSettings`, `lib/gateway-setup.ts#loadPrices`, `#loadGatewayStatus`) |
| 79 | GET | `/api/settings/products` | `Bauherr` | - | `ProductsView` | `api::settings`, `store` | `(shell)/settings/products/page.tsx`, `(shell)/settings/products/new/page.tsx` (`lib/settings.ts#loadProducts`) |
| 80 | GET | `/api/settings/products/{id}` | `Bauherr` + `product_in_workspace` | - | `ProductPageView` | `api::settings`, `views` + `readiness` + `alerts` | `(shell)/settings/products/[id]/page.tsx` |
| 81 | GET | `/api/settings/products/{id}/connect` | `Bauherr` + `product_in_workspace` | - | `ConnectView` | `api::settings`, `views` | `(shell)/settings/products/[id]/connect/page.tsx` |
| 82 | GET | `/api/settings/workspace` | `Bauherr` | - | `WorkspaceView` | `api::settings`, `store` + `gateway` | `(shell)/settings/workspace/page.tsx` |

### 2.10 Settings: writes (all answer `FormState`)

| # | Method | Path | Extractor | Request | Module | Origin |
|---|---|---|---|---|---|---|
| 83 | POST | `/api/settings/profile/login` | `Bauherr` | `OwnLoginForm` | `api::settings`, `auth` | action `(shell)/settings/profile/actions.ts#saveOwnLogin` |
| 84 | POST | `/api/settings/agent-keys` | `Bauherr` | `AgentKeyForm` | `api::settings`, `auth` | action `(shell)/settings/actions.ts#mintOwnAgentKey` |
| 85 | POST | `/api/settings/agent-keys/{id}/revoke` | `Bauherr` (own key) | - | `api::settings`, `auth` | action `…#revokeOwnAgentKey` |
| 86 | POST | `/api/settings/api-key/rotate` | `Bauherr` | - | `api::settings`, `auth` | action `…#rotateOwnKey` |
| 87 | POST | `/api/settings/api-key/revoke` | `Bauherr` | - | `api::settings`, `auth` | action `…#revokeOwnKey` |
| 88 | POST | `/api/settings/workspace/general` | `Admin` | `GeneralForm` | `api::settings`, `store` | action `…#saveGeneral` |
| 89 | POST | `/api/settings/workspace/models` | `Admin` | `ModelsForm` | `api::settings`, `gateway` + `store` | action `…#saveModels` |
| 90 | POST | `/api/settings/workspace/key/rotate` | `Admin` | - | `api::settings`, `gateway` | action `…#rotateWorkspaceKey` |
| 91 | POST | `/api/settings/workspace/delete` | `Admin` | `DeleteWorkspaceForm` | `api::settings`, `store` + `gateway` | action `…#deleteWorkspace` |
| 92 | POST | `/api/settings/workspaces` | `Admin` | `NewWorkspaceForm` | `api::settings`, `store` + `gateway` | action `…#createWorkspace` |
| 93 | POST | `/api/settings/workspaces/{id}/restore` | `Admin` | - | `api::settings`, `store` + `gateway` | action `…#restoreWorkspaceAction` |
| 94 | POST | `/api/settings/prices/refresh` | `Admin` | - | `api::settings`, `gateway` | action `…#updatePricesNow` |
| 95 | POST | `/api/settings/connections` | `Admin` | `ConnectionForm` | `api::settings`, `store` + `gateway` + `secrets` | action `…#saveConnection` |
| 96 | POST | `/api/settings/connections/{id}/verify` | `Admin` | - | `api::settings`, `forge_io` (reader) + `gateway` | action `…#verifyConnection` |
| 97 | POST | `/api/settings/connections/{id}/webhook-secret` | `Admin` | - | `api::settings`, `store` + `secrets` | action `(shell)/settings/webhook-action.ts#createWebhookSecret` |
| 98 | POST | `/api/settings/people/bauherren` | `Admin` | `NewBauherrForm` | `api::settings`, `auth` | action `(shell)/settings/actions.ts#createBauherr` |
| 99 | POST | `/api/settings/people/product-owners` | `Admin` | `NewProductOwnerForm` | `api::settings`, `auth` | action `…#createProductOwner` |
| 100 | POST | `/api/settings/people/{id}` | `Admin` | `BauherrForm` | `api::settings`, `auth` + `forge_io` (reader, `userExists`) | action `…#saveBauherr` |
| 101 | POST | `/api/settings/people/{id}/assignment` | `Admin` | `AssignmentForm` | `api::settings`, `auth` | action `…#saveAssignment` |
| 102 | POST | `/api/settings/people/{id}/role` | `Admin` | `RoleForm` | `api::settings`, `auth` | action `…#changeRole` |
| 103 | POST | `/api/settings/people/{id}/unlock` | `Admin` | - | `api::settings`, `auth` | action `…#unlockBauherr` |
| 104 | POST | `/api/settings/products` | `Admin` | `NewProductForm` | `api::settings`, `store` + `intake` | action `…#createProductWithRepo` |
| 105 | POST | `/api/settings/products/{id}/repositories` | `Admin` | `RepositoryForm` | `api::settings`, `store` + `intake` | action `…#addRepository` |
| 106 | POST | `/api/settings/products/{id}/path-sets` | `Admin` | `PathSetsForm` | `api::settings`, `store` | action `…#savePathSets` |
| 107 | POST | `/api/settings/products/{id}/state` | `Admin` | `ProductStateForm` | `api::settings`, `store` + `engine` (deferred) | action `(shell)/settings/state-action.ts#setProductState` |
| 108 | POST | `/api/settings/products/{id}/executor` | `Admin` | `ExecutorForm` | `api::settings`, `store` | action `(shell)/settings/products/[id]/actions.ts#saveExecutor` |
| 109 | POST | `/api/settings/products/{id}/release-mode` | `Admin` | `ReleaseModeForm` | `api::settings`, `store` | action `…#saveReleaseMode` |
| 110 | POST | `/api/settings/products/{id}/intake` | `Admin` | `IntakeForm` | `api::settings`, `store` | action `…#saveIntake` |
| 111 | POST | `/api/settings/products/{id}/gates` | `Admin` | `GatesForm` | `api::settings`, `store` | action `…#saveGates` |
| 112 | POST | `/api/settings/products/{id}/proof` | `Admin` | `ProofForm` | `api::settings`, `store` | action `…#saveProof` |
| 113 | POST | `/api/settings/products/{id}/forge-checks/copy` | `Admin` | - | `api::settings`, `store` | action `…#copyForgeChecks` |
| 114 | POST | `/api/settings/products/{id}/readiness/fix` | `Admin` | `ReadinessCheckForm` | `api::settings`, `readiness` | action `…#saveReadinessFix` |
| 115 | POST | `/api/settings/products/{id}/readiness/check` | `Admin` | - | `api::settings`, `readiness` + `forge_io` (reader) | action `…#checkReadinessNow` |
| 116 | POST | `/api/settings/products/{id}/readiness/ticket` | `Bauherr` + `may_decide` | `ReadinessCheckForm` | `api::settings`, `readiness` + `forge_io` (writer) | action `…#makeReadinessTicket` |
| 117 | POST | `/api/settings/products/{id}/alerts` | `Admin` | `AlertsForm` | `api::settings`, `alerts` | action `(shell)/settings/products/[id]/alerts.ts#saveAlerts` |
| 118 | POST | `/api/settings/products/{id}/alerts/secret` | `Admin` | - | `api::settings`, `alerts` + `secrets` | action `…#createAlertSecret` |
| 119 | POST | `/api/settings/remove` | `Admin` | `RemoveForm` | `api::settings`, `store` + `mirror` | action `(shell)/settings/actions.ts#removeDoc` |

### 2.11 Machine and operations

| # | Method | Path | Extractor | Request | Response | Module | Origin |
|---|---|---|---|---|---|---|---|
| 120 | GET | `/api/changes` | `Bauherr`, but every refusal (no session, Product owner) answers 401 `{"error":"unauthorized"}` | `ChangesQuery` | `ChangesView` | `api::changes`, `store` | REST `api/changes/route.ts` (unchanged) |
| 121 | GET | `/api/health` | none | - | `HealthBody` (200 or 503) | `api::health`, `jobs` | REST `api/health/route.ts` (shape unchanged; staleness from `schedules`) |
| 122 | POST | `/api/hooks/{connection}` | none (forge signature: `x-hub-signature-256` or `x-gitlab-token`) | raw body | 202 empty; 401 empty; 413 empty | `api::hooks`, `mirror` + `jobs` | REST `api/hooks/[connection]/route.ts` (unchanged) |
| 123 | POST | `/api/alerts/{product}` | none (`Authorization: Bearer <secret>`) | Grafana or Alertmanager JSON, or `AlertBody` | 202 `AlertResult`; 404; 429; 413; 400 / 502 `ApiErrorBody` | `api::alerts`, `alerts` + `forge_io` (writer) | REST `api/alerts/[product]/route.ts` (unchanged) |
| 124 | POST | `/mcp` | `AgentKey`, fallback personal key | JSON-RPC (`initialize`, `tools/list`, `tools/call`, `notifications/*`) | JSON-RPC, `application/json` | `mcp`, `runs` + `engine` | `mcp/route.ts`, `core/run/mcp/*` (10 tools, schemas unchanged) |
| 125 | GET, DELETE | `/mcp` | none | - | 405 | `mcp` | `mcp/route.ts` (stateless: no stream, no session to end) |
| 126 | GET | `/api/fake-forge` | none; only compiled with feature `fake-forge`, else 404 | query `repo`, `number` | `FakeForgeView` | `api::fake_forge`, `seed` | REST `api/fake-forge/route.ts` (e2e only) |

### 2.12 Dropped routes

| Route | Was | Port |
|---|---|---|
| `ANY /api/[...slug]` (Payload REST, incl. `/api/bauherren/login`, `/me`, `/logout`) | `app/(payload)/api/[...slug]/route.ts` | Not ported; 404. Callers: `e2e/admin-pages.spec.ts`, `tests/login-rest.test.ts`, `docs/auth.md` move to rows 2, 3, 6 |
| `/admin*` | Payload admin UI, `proxy.ts` gate | Not ported; SPA 404 |
| `/tickets/:id?tab=` 307 redirect | `src/proxy.ts#legacyTicketUrl` | SPA loader redirect (section 4) |
| Next server-action POSTs to page URLs | `Next-Action` header | Replaced by rows above |

## 3. DTO catalogue

"Identical" = the JSON equals the named TypeScript type field for field (so ts-rs output replaces the import). "Date to string" = identical except `Date` fields become ISO strings. "New" = no single TS type; the fields list is the contract.

### 3.1 Request DTOs: typed actions and queries

| DTO | Fields | Mirrors | Identical |
|---|---|---|---|
| `LoginRequest` | `email: string`, `password: string` | form fields of `lib/actions.ts#login` | New |
| `SelectWorkspaceRequest` | `slug: string` | arg of `lib/actions.ts#selectWorkspace` | New |
| `BoardQuery` | `product?: string`, `relation?: string`, `group?: string` (invalid values fall back: no product, no relation, `group` only `parent`); `show` stays client-side | `lib/factory.ts#parseSearch`, `lib/board-relations.ts#parseView` | New |
| `LaneQuery` | path `stage: intake\|brief\|build\|verify\|ship`; `product?: number`, `relation?: blocking\|blocked`, `parent?: with\|without`, `limit?: number`, `cursor: LaneCursor` | zod `input` in `(shell)/lane-actions.tsx` (without `show`) | New |
| `PageQuery` | `limit?: number`, `cursor: InboxCursor` | zod `input` in `(shell)/inbox/actions.ts` | New |
| `MoveCardRequest` | `recordId: number`, `afterId: number \| null` | args of `(shell)/actions.ts#moveCard` | New |
| `DecideRequest` | `ask: string`, `choice: string`, `seq: number`, `note?: string`, `answers?: Record<string,string>`, `ownAnswers?: Record<string,string>`, `dropRelations?: number[]`, `criteria?: string[]` | `core/decide.ts#Decision` (zod `input` in `(shell)/tickets/actions.ts` minus `recordId`) | Identical to `Decision` |
| `ArchiveRequest` | `reason?: string` (trim, 1..1000) | zod `input` in `(shell)/tickets/archive-actions.ts` minus `recordId` | New |
| `AnswerRequest` | `decisionId: string`, `option?: string`, `own?: string`, `ref?: string` | `core/refine/answer.ts#AnswerInput` minus `recordId` | New |
| `PinRequest` | `attachment: number`, `x: number` (0..100), `y: number` (0..100), `text: string` | `core/refine/answer.ts#PinInput` minus `recordId` | New |
| `RetryRequest` | `failedId: number` | `retryInput` in `(shell)/tickets/refine-actions.ts` minus `recordId` | New |
| `RelationRequest` | `group: part-of\|blocked-by\|blocks\|relates-to`, `other: number` (mirror item id) | zod `input` in `(shell)/tickets/relation-actions.ts` minus `recordId`; `core/views/ticket-relations.ts#RelationGroup` | New |
| `CandidateQuery` | `query: string` (max 200) | arg of `searchRelationCandidates` | New |
| `TextRequest` | `text: string` (trim, 1..10000) | `(shell)/inbox/steer.ts` `input`, `(shell)/tickets/run-actions.ts` `steer`, `sendMessageAction` arg | New |
| `RequestsQuery` | `product?: string`, `show?: string` (default `open`) | `(shell)/requests/page.tsx` search params | New |
| `RequestsMoreQuery` | `product: number`, `show: open\|live\|closed\|mine`, `limit?: number`, `cursor: RequestCursor` | zod `input` in `(shell)/requests/more-actions.tsx` | New |
| `ChooseProductRequest` | `product: number` | arg of `chooseRequestProduct` | New |
| `NewRequestQuery` | `product?: string`, `draft?: string` | `(shell)/requests/new/page.tsx` search params | New |
| `CommentRequest` | `conversationId: number`, `text: string` (max 10000), `fileIds: number[]` (max 10) | zod `input` in `(shell)/requests/actions.ts` minus `recordId` | New |
| `NewDraftRequest` | `workspace?: number`, `product: number` | zod `input` in `api/requests/route.ts` | Identical |
| `RequestAction` | tagged by `action`: `{action:'message', text: string, fileIds: number[]}` \| `{action:'type', type: bug\|change\|question\|chore}` \| `{action:'send'}` \| `{action:'join'}` \| `{action:'close'}` | zod `action` in `api/requests/[id]/route.ts`; `components/request/request-api.ts#RequestAction` | Identical |
| `NewConversationRequest` | `workspace?: number`, `title: string`, `recordId?: number` | zod `input` in `api/conversations/route.ts` | Identical |
| `NewMessageRequest` | `text: string`, `fileIds: number[]` (default `[]`) | zod in `api/conversations/[id]/route.ts` | Identical |
| `InsightsQuery` | `days?: string` (7\|30\|90, else 30), `product?: string` | `lib/insights.ts#parseInsights` | New |
| `MemoryQuery` | `scope?: string` (`factory`\|`workspace`\|`product-<id>`), `product?: string` | `(shell)/memory/page.tsx` search params | New |
| `SaveDocumentRequest` | `scope: factory\|workspace\|product`, `product?: number`, `body: string` | zod `input` in `(shell)/memory/document-actions.ts` (`DocumentChoice` + `body`) | Identical |
| `RetroStartQuery` | `product?`, `range?`, `tag?`, `from?`, `to?`, `since?`: all `string` | `lib/retro-start.ts#startData` params | New |
| `StartRetroRequest` | `product`, `range`, `tag`, `from`, `to`, `since`: all `string` (form) | `FIELDS` in `(shell)/memory/retro/actions.ts` | New |
| `ProposalRef` | `id: string` | arg `id` of `acceptProposalAction` | New |
| `OutcomeDecideRequest` | `id: string`, `value: undecided\|keep\|discard` | args of `decideChangeAction`, `decideTicketAction`; `core/retro/schema.ts#Decision` | New |
| `OutcomeEditRequest` | `id: string`, `add: string` | args of `editChangeAction` | New |
| `ReleasesQuery` | `product?: string` | `(shell)/releases/page.tsx` search params (`refused` stays client-side) | New |
| `NoteEditRequest` | `item: string`, `title: string`, `text: string`, `area: string` | form fields of `editNoteAction`; `core/releases/notes-store.ts#ItemEdit` | New |
| `NoteAddRequest` | `kind: string` (`new`\|`fixed`; anything else is silently skipped), `title`, `text`, `area`: `string` | form fields of `addNoteAction` | New |
| `NoteRef` | `item: string` | form field of `removeNoteAction` | New |
| `ReleaseStartRequest` | `version: string` (trimmed) | form field of `releaseAction` | New |
| `ReleaseAnswerRequest` | `run: string`, `option: string` (invalid values are silently ignored) | form fields of `answerReleaseAction`; `core/releases/run-steps.ts#RunOption` | New |
| `AuditQuery` | `actor?: string` | `lib/settings-diagnostics.ts#loadAudit` filter | New |
| `ChangesQuery` | `tables?: string` (comma list of `ChangeTable`; absent = all) | `api/changes/route.ts` | Identical |
| `AlertBody` | `title: string`, `fingerprint: string` (or a Grafana / Alertmanager payload) | `core/alerts/parse.ts` | Identical |

### 3.2 Request DTOs: settings forms (values are raw strings, see 1.3)

| DTO | Fields | Mirrors (handler reading the `FormData`) |
|---|---|---|
| `OwnLoginForm` | `githubLogin` | `(shell)/settings/profile/actions.ts#saveOwnLogin` |
| `AgentKeyForm` | `label` | `(shell)/settings/actions.ts#mintOwnAgentKey` |
| `GeneralForm` | `name` | `lib/workspace-handlers.ts#saveGeneral` |
| `ModelsForm` | `budgetUnit`, `budgetAmount`, `tier_cheap`, `tier_standard`, `tier_strong` | `lib/workspace-handlers.ts#saveModels` |
| `DeleteWorkspaceForm` | `confirm` | `lib/workspace-handlers.ts#deleteWorkspace` |
| `NewWorkspaceForm` | `name`, `slug` | `lib/workspace-handlers.ts#createWorkspace` |
| `ConnectionForm` | `id?`, `kind`, `name`, `provider`, `auth`, `baseUrl`, `appId`, `installationId`, `awsRegion`, `vertexProject`, `vertexRegion`, `azureResource`, `azureTenant`, `azureClient`, `writesMockups`, `secret` | `lib/connection-handlers.ts#saveConnection`, `src/lib/connection.ts#forgeConfig`, `PRESET_FIELDS` |
| `NewBauherrForm` | `email`, `role`, `workspaces: string[]` | `lib/bauherren-handlers.ts#createBauherr` |
| `NewProductOwnerForm` | `email`, `workspace`, `scope`, `products: string[]` | `lib/bauherren-handlers.ts#createProductOwner` |
| `BauherrForm` | `role`, `workspaces: string[]`, `githubLogin`, `oidcSubject` | `lib/bauherren-handlers.ts#saveBauherr` |
| `AssignmentForm` | `workspace`, `scope` (`none` removes), `products: string[]` | `lib/bauherren-handlers.ts#saveAssignment` |
| `RoleForm` | `role`, `from` | `lib/bauherren-handlers.ts#changeRole` |
| `NewProductForm` | `name`, `slug`, `connection`, `fullName` (`__other` reads `repoOther`), `repoOther`, `open` | `lib/product-handlers.ts#createProductWithRepo` |
| `RepositoryForm` | `connection`, `fullName`, `readTickets` | `lib/product-handlers.ts#addRepository` |
| `PathSetsForm` | `sets` | `lib/product-handlers.ts#savePathSets` |
| `ProductStateForm` | `state` | `(shell)/settings/state-action.ts#setProductState` |
| `ExecutorForm` | `executor` | `lib/product-sections.ts#parseExecutor` |
| `ReleaseModeForm` | `releaseMode` | `lib/product-sections.ts#parseReleaseMode` |
| `IntakeForm` | `outsideIssuesPerDay`, `reporterRemindDays`, `reporterSilentDays`, `excludedLabels`, `autoClose` | `lib/product-sections.ts#parseIntake` |
| `GatesForm` | `backlogBriefLimit`, `autoAcceptMaxSendBack`, `riskAreas: string[]`, `autoAccept` | `lib/product-sections.ts#parseGates` |
| `ProofForm` | `requiredChecks`, `deployChecks`, `deployWaitMinutes`, `stagingUrl` | `lib/product-sections.ts#parseProof` |
| `ReadinessCheckForm` | `check` | `checkIdOf` in `(shell)/settings/products/[id]/actions.ts`; `core/readiness/checks.ts#CheckId` |
| `AlertsForm` | `incidentIntake` | `(shell)/settings/products/[id]/alerts.ts#saveAlerts` |
| `RemoveForm` | `collection` (`products`\|`repositories`\|`ticket_sources`\|`bauherren`), `id` | `lib/product-handlers.ts#removeDoc` |

### 3.3 Result DTOs

| DTO | Fields | Mirrors | Identical |
|---|---|---|---|
| `ApiErrorBody` | `error: string` | `lib/unauthorized.ts`, route refusals | Identical |
| `ActionResult` | `error?: string` | `DecisionResult`, `ArchiveResult`, `RelationResult`, `RunActionResult`, `CommentResult`, `DocumentResult`, `ActionResult` (their action files) | Identical |
| `FormState` | `saved?: boolean`, `error?: string`, `fields?: Record<string,string>`, `notice?: string`, `redirect?: string` | `lib/settings.ts#FormState` | Identical plus `redirect` |
| `RefineResult` | `error?: string`, `failed?: boolean` | `(shell)/tickets/refine-actions.ts#RefineResult` | Identical |
| `SteerResult` | `error?: string`, `outcome?: SteerOutcome` | `(shell)/inbox/steer.ts#SteerResult` | Identical |
| `SteerOutcome` | `{kind:'answer'}` \| `{kind:'comment', body: string}` \| `{kind:'decide', input: DecideIntent}` | `core/steer/turn.ts#SteerOutcome` | Identical |
| `DecideIntent` | `recordId: number`, `ask: string`, `seq: number`, `choice: string`, `note?: string`, `criteria?: string[]`, `answers?: Record<string,string>` | `core/steer/intent.ts#DecideIntent` | Identical |
| `OutcomeResult` | `outcome?: Outcome`, `error?: string` | `(shell)/memory/retro/actions.ts#OutcomeResult` | Identical |
| `StartRetroResult` | `id?: number`, `error?: string` (replaces the three redirects of `startRetroAction`; invalid input = neither field) | New | New |
| `MoveCardResult` | `moved: boolean` | return of `moveCard` | Identical |
| `IdResult` | `id: number` | `{id}` of the REST creates; return of `startRequestConversation` (was a bare number) | Identical |
| `UploadReceipt` | `attachmentId: number`, `proofId: number \| null` | `core/attachments/store.ts#Received` | Identical |
| `StoredFile` | `id: number`, `name: string`, `contentType: string`, `bytes: number` | `core/conversations/store.ts#StoredFile` | Identical |
| `AlertResult` | `opened: number`, `commented: number`, `ignored: number` | `core/alerts/route.ts`, `core/alerts/receive.ts#AlertOutcome` | Identical |
| `ChangesView` | `v: number`, `stamps: Record<ChangeTable, number \| null>` (epoch ms; only the asked tables; no Workspace: `{v:0, stamps:{}}`) | `api/changes/route.ts`; `lib/change-tables.ts#ChangeTable` | Identical |
| `HealthBody` | `ok: boolean`, `version: string`, `commit: string`, `startedAt: string`, `stale?: string[]` (only with 503) | `api/health/route.ts` | Identical |
| `FakeForgeView` | `{calls, issues}` or `{blockedBy, parent}` | `api/fake-forge/route.ts` | Identical |
| `RepositoryNames` | `string[] \| null` (null on any forge error or after 3000 ms) | return of `lib/settings.ts#listRepos` | Identical |

### 3.4 Response DTOs: page views

| DTO | Fields | Mirrors | Identical |
|---|---|---|---|
| `LoginConfig` | `signedIn: boolean`, `oidc: boolean`, `oidcName: string \| null` | `login/page.tsx` (`getPerson`, `src/lib/oidc.ts#oidcEnabled`, `#oidcDisplayName`) | New |
| `Me` | `id: number`, `email: string`, `role: admin\|bauherr\|product-owner`, `admin: boolean`, `productOwner: boolean`, `githubLogin: string \| null`, `workspaces: WorkspaceRef[]` (`[]` for a Product owner), `current: WorkspaceRef \| null`, `waitingOnYou: number` (0 for a Product owner or no Workspace), `holds: NoAgentHold[] \| null` (null for a Product owner or no Workspace), `version: string`, `publicUrl: string` | props of `components/AppShell.tsx` / `components/AppSidebar.tsx`; `(shell)/settings/profile/page.tsx`; `lib/version.ts#appVersion`; `src/lib/oidc.ts#publicUrl` | New |
| `WorkspaceRef` | `id: number`, `slug: string`, `name: string` | `lib/session.ts#Workspace` (without `knowledgeRepo`, `knowledgeConnection`) | New |
| `FactoryView` | `lanes: Board`, `parents: Board \| null`, `parkedAndHeld: Board`, `stats: Stats`, `held: Hold[]`, `someday: SomedayLine[]`, `products: ProductRef[]`, `relations: RelationCounts`, `capacity: Capacity`, `forgeHolds: ForgeHold[]` | `Awaited<ReturnType<typeof loadFactory>>` in `lib/factory.ts` plus the `holds` prop of `components/factory/ForgeHoldBanner.tsx` | New (`someday` and `forgeHolds` differ) |
| `SomedayLine` | `product: number`, `repo: string`, `count: number`, `href: string` | `core/views/someday.ts#SomedayCount` with `forge` and `config` replaced by `href` (`lib/factory.ts#somedayHref` runs in Rust; connection config does not leave the server) | New |
| `ForgeHold` | `message: string`, `until: string` | `core/forge/limits.ts#Hold` as mapped in `(shell)/page.tsx` | New |
| `RelationCounts` | `blocking: number`, `blocked: number` | return of `core/views/board.ts#relationCounts` | Identical |
| `ProductRef` | `id: number`, `name: string` | `lib/factory.ts#productsIn`, `lib/git-connections.ts` rows, `InsightsView.products` | Identical |
| `LaneChunk` | `cards: BoardCard[]`, `cursor: LaneCursor \| null` | return of `moreCards` with `items: Item<ReactNode>[]` replaced by data | New |
| `InboxView` | `you: InboxChunk` | `core/views/inbox.ts#loadInbox` result, group `you` only | New |
| `InboxMore` | `cards: BoardCard[]`, `cursor: InboxCursor \| null` | return of `moreInbox` with `rows: InboxRow[]` replaced by cards (`rowOf` runs in the browser) | New |
| `TicketPage` | `view: TicketView`, `relations: TicketRelations \| null`, `feed: FeedItem[]`, `steer: ConversationMessage[]`, `builtShape: DriftLine[] \| DiffLine[] \| null`, `may: boolean` | `(shell)/tickets/[id]/page.tsx` (`ticket`, `loadTicketRelations`, `runFeed`, `mayDecide`); `components/ticket/ChatTabBody.tsx` (`findSteerConversation` + `listMessages`, `core/record/diff.ts#diffLines` / `#driftOf`) | New |
| `TicketRefsView` | `byId: Record<string, TicketRef>`, `byMention: Record<string, TicketRef>` | `core/views/refs.ts#TicketRefs` | Maps to objects |
| `RunTarget` | `recordId: number`, `stage: Stage` | `core/views/run.ts#RunPage` (`ticket.recordId`, `stage`); the rest of `RunPage` has no UI reader | New |
| `RequestsView` | `products: ListedProduct[]`, `product: ListedProduct \| null`, `show: RequestFilter`, `counts: RequestCounts \| null`, `list: RequestListRow[]`, `cursor: RequestCursor \| null`, `staff: boolean` | `(shell)/requests/page.tsx` (`readableProducts`, `chosenProduct`, `requestTotals`, `requestChunk`, `isBauherr`) | New |
| `ListedProduct` | `id: number`, `name: string`, `workspace: number` | `lib/requests.ts#ListedProduct` | Identical |
| `RequestCounts` | `open: number`, `live: number`, `closed: number`, `mine: number` | return of `core/views/request-list.ts#requestCounts` | Identical |
| `RequestsMore` | `list: RequestListRow[]`, `cursor: RequestCursor \| null` | return of `lib/requests.ts#requestChunk` (was `rows: ReactNode[]`) | New |
| `NewRequestView` | `workspace: number \| null`, `products: ProductRef[]`, `product: number \| null`, `resumed: ResumedDraft \| null` | props of `components/request/NewRequest.tsx` built in `(shell)/requests/new/page.tsx` | New |
| `ResumedDraft` | `id: number`, `product: number`, `messages: ConversationMessage[]`, `draft: DraftView \| null` | `resume()` in `(shell)/requests/new/page.tsx`; `components/request/NewRequest.tsx#Initial` | Identical |
| `RequestState` | `messages: ConversationMessage[]`, `draft: DraftView \| null` | `components/request/request-api.ts#RequestState` | Identical |
| `Messages` | `messages: ConversationMessage[]` | `api/conversations/[id]/route.ts` GET | Identical |
| `InsightsPageView` | `view: InsightsView`, `analyticsUrl: string \| null` | `(shell)/insights/page.tsx` (`insightsPage`, `lib/gateway-ui.ts#gatewayAnalyticsUrl`) | New |
| `MemoryView` | `products: MemoryProduct[]`, `current: string` (resolved scope value), `choice: DocumentChoice`, `body: string`, `versions: MemoryVersion[]`, `maxLines: number`, `mayChange: boolean`, `repoFiles: InstructionFilesView \| null` | `(shell)/memory/page.tsx` (`memoryProducts`, `lib/memory-scope.ts#pickScope`, `readDocument`, `documentVersions`, `instructionFilesOf`, `mayDecide`) | New |
| `DocumentChoice` | `scope: factory\|workspace\|product`, `product?: number` | `(shell)/memory/document-actions.ts#DocumentChoice` | Identical |
| `MemoryVersion` | `id: number`, `body: string`, `author: string` (account id), `authorEmail: string \| null`, `reason: DocumentReason`, `at: string` | `core/memory-documents.ts#DocumentVersion` plus the email `peopleOf` looked up | New |
| `RetroStartView` | `null`, or `products: MemoryProduct[]`, `product: MemoryProduct`, `last: Retro \| null`, `tags: string[]`, `since: string \| null`, `range: {from: string, to: string} \| null`, `preview: {accepted: number, runs: number, questions: number} \| null` | `lib/retro-start.ts#StartData` | Date to string; `undefined` to `null` |
| `RetroView` | `id: number`, `label: string`, `state: RetroState`, `agreed: string[]`, `entries: RetroEntry[]`, `titles: Record<string,string>`, `agreedProposals: Proposal[]` | `(shell)/memory/retro/[id]/page.tsx` (`loadRetro`, `messagesOf`, `proposalsOf`, `ticketTitles`) | New |
| `RetroEntry` | `id: string`, `role: assistant\|owner`, `body: string`, `proposals: Proposal[]`, `opening: Opening \| null` | `components/retro/retro-adapter.ts#RetroEntry` | Identical |
| `RetroOutcomeView` | `id: number`, `label: string`, `applied: boolean`, `outcome: Outcome`, `repos: {product: string, factory: string}`, `day: string` (`YYYY-MM-DD`) | props of `components/retro/RetroOutcome.tsx` built in `(shell)/memory/retro/[id]/outcome/page.tsx` | New |
| `ReleasesPageView` | `view: ReleasesView`, `panel: ReleasePanel \| null` | `(shell)/releases/page.tsx` + `components/releases/ReleaseSection.tsx` | New |
| `ApiKeyView` | `hasPersonalKey: boolean`, `keys: AgentKeyRow[]`, `sessions: SessionRow[]` | `(shell)/settings/api-key/page.tsx` (`hasApiKey`, `listAgentKeys`, `agentSessions`) | New |
| `AgentKeyRow` | `id: number`, `label: string`, `prefix: string`, `lastUsedAt: string \| null`, `revokedAt: string \| null` | `src/lib/api-key.ts` `AgentKeyRow`; `components/connect/AgentKeyTable.tsx` `Key` | `undefined` to `null` |
| `AuditRow` | `id: number`, `at: string`, `kind: string`, `actor: string` | return rows of `lib/settings-diagnostics.ts#loadAudit` | Identical |
| `PeopleView` | `people: PersonRow[]`, `assignable: AssignableWorkspace[]` (`[]` unless admin) | `(shell)/settings/bauherren/page.tsx` | New |
| `PersonRow` | `id: number`, `email: string`, `role: string`, `workspaces: {id, name}[]`, `assignments: {workspace: {id, name}, scope: workspace\|products, products: {id, name}[]}[]`, `locked: boolean`, `githubLogin: string`, `oidcLinked: boolean`, `oidcSubject: string` (empty unless admin) | `components/people/types.ts#Person` (= row of `lib/settings-people.ts#loadBauherren`) | Identical |
| `AssignableWorkspace` | `id: number`, `name: string`, `products: {id, name}[]` | `components/people/types.ts#Assignable` element | Identical |
| `ConnectionsView` | `connections: ConnectionRow[]`, `webhooks: Record<string, WebhookState>`, `presets: Record<string, PresetInfo>` | `(shell)/settings/connections/page.tsx` | New |
| `ConnectionRow` | `inUse: boolean`, `id: number`, `name: string`, `kind: string`, `provider: string`, `config: Record<string,string>` (keys `baseUrl`, `appId`, `installationId`, `awsRegion`, `vertexProject`, `vertexRegion`, `azureResource`), `status: failed\|ok\|none`, `detail: string` | row of `lib/settings.ts#loadConnections` | Identical |
| `WebhookState` | `hasSecret: boolean`, `deliveredAt: string \| null` | `lib/webhook.ts#WebhookState` | Identical |
| `PresetInfo` | `required: string[]`, `hint: string` | value of `lib/settings.ts#connectionPresets` | Identical |
| `HealthView` | `health: Health`, `spend: Spend \| null`, `gatewayOn: boolean` | `(shell)/settings/health/page.tsx` | New |
| `Health` | `queued: number`, `running: number`, `failed: number`, `oldestQueued: string \| null`, `forges: {name: string, limits: ForgeLimits}[]`, `sources: {repo: string, polledAt: string \| null, error: string \| null}[]` | return of `lib/settings-diagnostics.ts#loadHealth` (counts read `jobs`, not `payload-jobs`) | Identical |
| `Spend` | `spentUsd: number`, `limitUsd: number \| null` | `src/lib/gateway-admin.ts#budgetStatus` result | Identical |
| `ModelsView` | `workspace: WorkspaceSettings`, `prices: Prices`, `gateway: GatewayStatus` | `(shell)/settings/models/page.tsx` | New |
| `WorkspaceSettings` | `name: string`, `slug: string`, `budgetUnit: usd\|tokens`, `budgetUsd30d: number \| null`, `budgetTokens30d: number \| null`, `modelByTier: Record<string,string>`, `modelChoices: (string \| [string, string])[] \| null`, `placeholders: {cheap, standard, strong: string}`, `tiersRequired: boolean`, `spend: Spend \| null`, `gatewayOn: boolean` | return of `lib/settings.ts#loadWorkspaceSettings` | Identical |
| `Prices` | `enabled: boolean`, `status: PriceStatus \| null` | `lib/gateway-setup.ts#Prices` | Identical |
| `GatewayStatus` | `on: boolean`, `up: boolean \| null`, `message: string \| null`, `checkedAt: string \| null` | `lib/gateway-setup.ts#GatewayStatus` | Identical |
| `ProductsView` | `connections: ProductRef[]` (github and gitlab only), `products: ProductRow[]` | return of `lib/settings.ts#loadProducts` | Identical |
| `ProductRow` | `id: number`, `name: string`, `slug: string`, `deploy: {stagingUrl: string}`, `pathSetsText: string`, `state: observing\|active`, `tickets: number`, `blocked: string`, `repositories: {id, fullName}[]`, `sources: {id, repo, connection, cursor, polledAt}[]`, `setup: {rows: {id, label, word, tone}[], open: number}` | `productRow` in `lib/settings.ts`; `lib/product-setup.ts#setupOf` | Identical |
| `ProductPageView` | `product: ProductSettings`, `readiness: ReadinessView \| null`, `connections: ProductRef[]`, `alerts: AlertState`, `forgeChecks: string[]`, `danger: {tickets: number, blocked: string} \| null` (null unless admin) | `(shell)/settings/products/[id]/page.tsx` (`productSettings`, `readiness`, `gitConnections`, `alertState`, `forgeCheckNames`, `recordCountOf`, `blockedBy`) | New |
| `AlertState` | `enabled: boolean`, `hasSecret: boolean` | `core/alerts/store.ts#AlertState` | Identical |
| `ConnectView` | `product: ProductSettings`, `look: FirstLook` | `(shell)/settings/products/[id]/connect/page.tsx` | New |
| `WorkspaceView` | `settings: WorkspaceSettings \| null` (null without a Workspace), `archived: ArchivedWorkspace[]` (`[]` unless admin), `impact: DeleteImpact \| null` (null unless admin), `restoreDays: number` (14) | `(shell)/settings/workspace/page.tsx` | New |
| `ArchivedWorkspace` | `id: number`, `name: string`, `slug: string`, `archivedAt: string`, `purgeAt: string` | `src/lib/workspace-delete.ts` `ArchivedWorkspace` | Identical |
| `DeleteImpact` | `products: number`, `sessions: number`, `connections: number` | return of `src/lib/workspace-delete.ts#deleteImpact` | Identical |

### 3.5 Shared view types served unchanged (`core/views`)

| DTO | Fields | Mirrors | Identical |
|---|---|---|---|
| `Board` | `stages: Record<Stage, BoardCard[]>`, `held: HeldItem[]`, `parked: BoardCard[]`, `totals: Record<Stage, number> \| null` | `core/views/board.ts#Board` | Identical |
| `BoardCard` | `recordId`, `number: number`; `repo`, `title: string`; `product: {id, name}`; `stage: Stage`; `waitingOn: WaitingOn`; `state: TicketState`; `status: TicketStatus`; `detail: string \| null`; `enteredAt: string`; `run: {role: builder\|reviewer\|verifier, leasedBy: string \| null} \| null`; `rank: number`; `cardKind: brief\|result\|question \| null`; `cardReason`, `parkedReason: string \| null`; `closedAs: ClosedAs \| null`; `criteria: {met, total} \| null`; `adopted: {pr: number, author: string} \| null`; `noSession: NoSession \| null`; `progress: Progress \| null`; `silentMinutes: number \| null`; `backFrom: {stage: Stage, at: string} \| null`; `relations: CardRelations \| null` | `core/views/board.ts#BoardCard` | Identical |
| `CardRelations` | `blocks`, `blockedBy: RelatedTicket[]`; `parent: (RelatedTicket & {parts: Parts}) \| null`; `parts: Parts \| null` | `core/views/relations.ts#CardRelations` | Identical |
| `RelatedTicket` (card) | `number: number`, `title: string`, `stage: string`, `recordId: number \| null` | `core/views/relations.ts#RelatedTicket` | Identical |
| `Parts` | `done: number`, `total: number`, `tickets: RelatedTicket[]` | `core/views/relations.ts#Parts` | Identical |
| `NoSession` | `role: string`, `since: string` | `core/views/rows.ts#NoSession` | Identical |
| `Progress` | `step: number`, `of: number` | `core/views/card-meta.ts#Progress` | Identical |
| `ClosedAs` | `answered\|not-a-bug\|duplicate\|not-planned\|discarded\|closed-on-forge\|archived` | `core/views/rows.ts#ClosedAs` | Identical |
| `TicketState` | `owner\|agents\|stuck\|others\|none` | `core/views/status.ts#TicketState` | Identical |
| `TicketStatus` | the 22 values of `STATUSES` | `core/views/status.ts#TicketStatus` | Identical |
| `LaneCursor` | `rank: number`, `enteredAt: string`, `id: number` | `core/views/lanes.ts#LaneCursor` | Identical |
| `InboxChunk` | `cards: BoardCard[]`, `total: number`, `cursor: InboxCursor \| null` | `core/views/inbox.ts#InboxChunk` | Identical |
| `InboxCursor` | `updatedAt: string`, `id: number`, `blocked: boolean` | `core/views/inbox.ts#InboxCursor` | Identical |
| `Stats` | `stages: StageStat[]`, `totals: Totals` | `core/views/stats.ts#Stats` | Identical |
| `StageStat` | `stage: Stage`, `counts: {owner, agents, stuck, others: number}`, `total: number`, `medianSeconds: number \| null`, `runs: LiveRunView[]` | `core/views/stats.ts#StageStat` | Identical |
| `LiveRunView` | `recordId`, `number: number`; `role: builder\|reviewer\|verifier`; `leasedBy: string \| null`; `status: queued\|claimed` | `core/views/stats.ts#LiveRunView` | Identical |
| `Totals` | `shippedLast7Days`, `finishedLast7Days: number`; `medianSecondsToAccept`, `firstPassAcceptRate`, `exceptionRate: number \| null`; `sentBackFromVerifyLast7Days`, `sentBackFromShipLast7Days: number` | `core/views/totals.ts#Totals` | Identical |
| `Hold` | tagged by `kind`: `product-observing {product, name, waiting}` \| `no-agent-connected {role, queued, byStage: {stage, queued}[]}` \| `runner-idle {queued}` \| `tickets-stuck {tickets: {recordId, repo, number}[]}` \| `sync-failed {repo, error, at: string \| null}` \| `checks-not-started {recordId, number, waitedMinutes}` | `core/views/holds.ts#Hold` | Identical |
| `NoAgentHold` | the `no-agent-connected` variant of `Hold` | `core/views/holds.ts#NoAgentHold` | Identical |
| `Capacity` | `builders`, `reviewers`, `slots`, `busy: number` | `core/views/capacity.ts#Capacity` | Identical |
| `TicketView` | `recordId`, `number: number`; `title: string`; `status: TicketStatus`; `noSession: NoSession \| null`; `closedAs: ClosedAs \| null`; `ended: accepted\|closed \| null`; `facts: IntakeFacts \| null`; `version: number`; `stage: Stage`; `waitingOn: WaitingOn`; `parked: string \| null`; `card: StoredCard \| null`; `decision: DecisionView \| null`; `acceptedUnmet: string[]`; `record: TicketRecord`; `source: {repo, number, title, body, url} \| null`; `fromReadiness: number \| null`; `checksNotStarted: NotStarted \| null`; `events: EventView[]`; `runs: RunView[]`; `failures: FailureView[]`; `proofs: ProofGroup[]`; `mockups: AttachmentView[]`; `refinement: RefinementView`; `commentFiles: CommentFile[]`; `comments: RequestComment[]`; `steering: SteerView[]`; `noMockup: boolean`; `pairs: ScreenPair[]`; `pullRequest: PullView \| null`; `verifySince: string \| null`; `similarItems: ItemHit[]`; `adopted: {pr, author} \| null`; `otherPulls: OtherPull[]`; `deploy: DeployView \| null`; `staging: StagingView \| null`; `deployUnconfirmed: boolean`; `positions: Positions \| null`; `canGoBack`, `canArchive`, `archived`, `restorable: boolean`; `timing: {time: TicketTime, cost: TicketCost}` | `core/views/ticket.ts#TicketView` | Date to string (`timing.time.createdAt`, `doneAt`) |
| `PullView` | `number: number`; `title`, `url`, `state`, `headSha`, `author: string`; `checks: CheckView[]` | `core/views/ticket.ts#PullView` | Identical |
| `CheckView` | `name`, `status: string`; `conclusion: string \| null`; `url: string` | `core/views/ticket-parts.ts#CheckView` | Identical |
| `StagingView` | `since: string`, `sha: string`, `url: string \| null` | `core/views/ticket.ts#StagingView` | Identical |
| `DeployView` | `reason: failed\|overdue`, `checks: string[]`, `url: string` | `core/views/ticket.ts#DeployView` | Identical |
| `ScreenPair` | `Pair` + `mockup: AttachmentView` | `core/views/ticket.ts#ScreenPair` | Identical |
| `RunView` | `id: number`; `stage: Stage`; `role`, `status: string`; `leasedBy: string \| null`; `steps: RunStep[]`; `error: string \| null`; `costUsd: number \| null`; `model: string \| null`; `criteriaChecks: CriteriaChecks`; `context: StoredContext \| null`; `startedAt`, `finishedAt: string \| null`; `beatAt: string` | `core/views/ticket-parts.ts#RunView` | Identical |
| `ProofGroup` | `criterion: string`, `proofs: ProofView[]` | `core/views/ticket-parts.ts#ProofGroup` | Identical |
| `ProofView` | `id: number`; `kind`, `source`, `sha: string`; `body`, `url: string \| null`; `attachment: {id, caption} \| null` | `core/views/ticket-parts.ts#ProofView` | Identical |
| `OtherPull` | `number: number`; `title`, `url`, `author: string`; `state: open\|draft` | `core/views/ticket-parts.ts#OtherPull` | Identical |
| `EventView` | `id: number`, `type: EventType`, `actor: Actor`, `at: string`, `label: string`, `kind: TimelineKind`, `tone: TimelineTone`, `state: string \| null`, `enters: Stage \| null` | `core/views/activity.ts#EventView` | Identical |
| `DecisionView` | `ask: string`, `options: string[]`, `recommended: string \| null`, `suggestedCriteria: string[] \| null`, `criteria: {id, text}[]`, `dropped: DroppedCriterion[]` | `core/views/decision.ts#DecisionView` | Identical |
| `SteerView` | `id: number`, `at: string`, `author: string`, `role: CommentRole`, `text: string`, `readAt: string \| null` | `core/views/steering.ts#SteerView` | Identical |
| `Positions` | `rounds: number`, `verifier: Position \| null`, `builder: Position \| null`, `handoffRunId: number \| null` | `core/views/positions.ts#Positions` | Identical |
| `Position` | `text: string`, `cut: boolean` | `core/views/positions.ts#Position` | Identical |
| `AttachmentView` | `id: number`, `caption: string`, `screen: string`, `bytes: number`, `html: boolean` | `core/views/attachments.ts#AttachmentView` | Identical |
| `FailureView` | `stage: Stage`, `runId: string`, `reason: string` | `core/views/failures.ts#FailureView` | Identical |
| `TicketTime` | `createdAt: string`, `doneAt: string \| null`, `closed: boolean`, `seconds: number`, `stays: Stay[]`, `you`, `verifyRounds`, `sentBack`, `briefsChanged: number` | `core/views/time-split.ts#TicketTime` | Date to string |
| `Stay` | `stage: intake\|brief\|build\|verify\|ship`, `seconds: number`, `split: Split` | `core/views/time-split.ts#Stay` | Identical |
| `Split` | `agent`, `you`, `ci`, `queued: number` | `core/views/time-split.ts#Split` | Identical |
| `TicketCost` | `costUsd: number \| null`, `measured: number`, `runs: number` | `core/views/cost-view.ts#TicketCost` | Identical |
| `TicketRelations` | `itemId: number`, `groups: Record<RelationGroup, RelatedItem[]>`, `parts: {done, total, tickets: PartTicket[]}` | `core/views/ticket-relations.ts#TicketRelations` | Identical |
| `RelatedItem` | `itemId`, `number: number`; `title`, `stage: string`; `open: boolean`; `recordId: number \| null` | `core/views/ticket-relations.ts#RelatedTicket` (Rust name differs: two TS types share the name) | Identical |
| `PartTicket` | `RelatedItem` + `finished: boolean` | `core/views/ticket-relations.ts#PartTicket` | Identical |
| `Candidate` | `itemId: number`, `number: number`, `title: string` | `core/views/ticket-relations.ts#Candidate` | Identical |
| `FeedItem` | `FeedRun \| FeedEvent`, tagged by `type` | `core/views/run-feed.ts#FeedItem` | Identical |
| `FeedRun` | `type: 'run'`, `id: number`, `stage: Stage`, `role`, `status: string`, `round: number`, `startedAt`, `endedAt: string \| null`, `beatAt: string`, `error: string \| null`, `steps: FeedStep[]` | `core/views/run-feed.ts#FeedRun` | Identical |
| `FeedStep` | `kind: StepKind`, `at: string`, `text: string`, `planStep: number \| null`, `output: string \| null`, `status: StepStatus`, `files: string[]`, `steer: {author: string, readAt: string \| null} \| null` | `core/views/run-feed.ts#FeedStep` | Identical |
| `FeedEvent` | `type: 'event'`, `id: number`, `stage: Stage`, `at: string`, `text: string` | `core/views/run-feed.ts#FeedEvent` | Identical |
| `TicketRef` | `recordId`, `number: number`; `title: string`; `stage: Stage` | `core/views/refs.ts#TicketRef` | Identical |
| `RequestListRow` | `row: TicketRow`, `status: RequestStatus`, `mine: boolean` | `core/views/request-status.ts#RequestListRow` | Date to string (inside `row`) |
| `TicketRow` | `recordId: number`; `product: {id, name}`; `repo: string`; `number: number`; `stage: Stage`; `waitingOn: WaitingOn`; `rank: number`; `card: StoredCard \| null`; `parked: string \| null`; `title: string`; `enteredAt: string`; `verifyRounds: number`; `reporterRound: number \| null`; `questionDrafted: boolean`; `ended: accepted\|closed \| null`; `closedAs: ClosedAs \| null`; `criteria: {met, total}`; `adopted: {pr, author} \| null`; `endedAt: string \| null`; `type`, `reporter: string`; `createdAt`, `changedAt: string`; `planSteps: number`; `moves: {type: string, at: string}[]`; `run: {role, leasedBy, step, planStep, silentMs} \| null`; `noSession: NoSession \| null` | `core/views/rows.ts#TicketRow` | Date to string (`enteredAt`, `endedAt`, `createdAt`, `changedAt`, `moves[].at`) |
| `RequestStatus` | `word: string`, `tone: neutral\|accent\|ok\|warn`, `mark: '!'\|'·'\|'◐'\|'✓'\|'×'`, `bucket: open\|live\|closed` | `core/views/request-status.ts#RequestStatus` | Identical |
| `RequestFilter` | `open\|live\|closed\|mine` | `core/views/request-status.ts#RequestFilter` | Identical |
| `RequestCursor` | `changedAt: string`, `id: number` | `core/views/request-list.ts#RequestCursor` | Identical |
| `RequestStory` | `recordId`, `number: number`; `title: string`; `status: TicketStatus`; `ended: accepted\|closed \| null`; `live: LiveVersion \| null`; `events: StoryEvent[]`; `about: {type, by, created, product: string}`; `links: {issue: string \| null, staging: string \| null}` | `core/views/request-story.ts#RequestStory` | Identical |
| `StoryEvent` | `id: string`, `kind: sent\|plan\|approved\|comment\|ready\|live\|closed`, `at`, `who`, `title`, `text: string`, `images: {id, caption}[]`, `files: {name, url, image}[]`, `lists: {heading, items: string[]}[]`, `seen: string \| null` | `core/views/request-story.ts#StoryEvent` (`StoryImage`, `StoryFile`, `StoryList`) | Identical |
| `InsightsView` | `days: 7\|30\|90`, `product: number \| null`, `products: ProductRef[]`, `time: TimeSummary`, `cost: CostSummary`, `outside: number \| null`, `models: ModelCostView`, `autoAccepted: {total, sentBack}`, `totals: Totals` | `core/views/insights-page.ts#InsightsView` | Identical |
| `TimeSummary` | `done: number`; `medianSeconds`, `verifyRoundsPerTicket`, `verifyRoundsMedian`, `moreThanOneRoundShare`, `sentBackShare: number \| null`; `stages: StageTime[]`; `largestWait: {part: you\|ci\|queued, stage} \| null`; `sentence: string \| null` | `core/views/insights.ts#TimeSummary` (`StageTime`, `LargestWait`) | Identical |
| `StageTime` | `stage`, `stays: number`, `seconds: number`, `split: Split` | `core/views/insights.ts#StageTime` | Identical |
| `CostSummary` | `rows: CostRow[]`, `total: {runs, measured, costUsd, medianPerTicket: number \| null}`, `tickets: {all, measured}`, `top: TopTicket[]` | `core/views/cost-view.ts#CostSummary` | Identical |
| `CostRow` | `key: intake\|brief\|build\|review\|verify`, `runs`, `measured`, `costUsd: number`, `perTicket: number \| null` | `core/views/cost-view.ts#CostRow` | Identical |
| `TopTicket` | `TicketCost` + `recordId`, `number: number`, `title: string`, `verifyRounds`, `leadSeconds: number` | `core/views/cost-view.ts#TopTicket` | Identical |
| `ModelCostView` | `rows: ModelCostRow[]`, `total`, `accepted: number`, `perAccepted: number \| null`, `requests`, `unpricedRequests: number`, `hasUnpriced: boolean`, `failedShare: number \| null`, `top: {model, cost, share} \| null` | `core/views/model-cost-view.ts#ModelCostView` | Identical |
| `ModelCostRow` | `key`, `model`, `provider: string`; `connection: string \| null`; `runs`, `requests`, `failed: number`; `failedShare`, `cost: number \| null`; `unpriced: boolean`; `unpricedRequests: number`; `perAccepted: number \| null`; `series: number[]`; `share: number \| null` | `core/views/model-cost-view.ts#ModelCostRow` | Identical |
| `SessionRow` | `id: number`, `role: string`, `label: string \| null`, `keyLabel: string`, `connectedAt`, `lastSeenAt: string`, `state: working\|idle\|silent\|closed`, `capacity: number`, `tickets: {recordId, number}[]` | `core/views/sessions.ts#SessionRow` | Identical |
| `FirstLook` | `issues: {open, readyForBrief, needingInformation, closedAsDuplicate, withoutActivityForAYear, heldForOutsideAuthor, assignedToPerson}`, `pullRequests: {open, closingAnIssue, notClosingAnIssue}`, `repository: {requiredChecks: string[], syncCompleted: boolean, issuesMirrored, pullRequestsMirrored: number, suggestForgeChecks: boolean, repositories: RepositoryFacts[]}` | `core/views/first-look.ts#FirstLook` | Identical |
| `RepositoryFacts` | `repo: string`, `defaultBranch: string \| null`, `branchProtected: yes\|no\|unknown \| null`, `requiredChecksOnForge: string[]`, `hasAgentsFile: boolean \| null`, `issueForms: number \| null`, `readAt: string \| null` | `core/views/first-look.ts#RepositoryFacts` | Identical |
| `ProductSettings` | `id: number`; `name`, `slug: string`; `state: observing\|active`; `executor: session\|runner`; `releaseMode: factory\|direct`; `riskAreas: string[]`; `pathSets: Record<string, string[]>`; `requiredChecks`, `deployChecks: string`; `deployWaitMinutes: number`; `stagingUrl: string`; `autoClose: boolean`; `excludedLabels: string[]`; `outsideIssuesPerDay`, `reporterRemindDays`, `reporterSilentDays`, `backlogBriefLimit: number`; `autoAccept: boolean`; `autoAcceptMaxSendBack: number`; `repositories: {id, fullName}[]`; `sources: SourceState[]` | `core/views/product-settings.ts#ProductSettings` | Identical |
| `SourceState` | `id: number`, `repo: string`, `connection`, `importedAt`, `lastPolledAt`, `lastError: string \| null`, `issuesMirrored`, `pullRequestsMirrored: number` | `core/views/product-settings.ts#SourceState` | Identical |
| `InstructionFilesView` | `read: boolean`, `multiRepo: boolean`, `files: {repo, path: string, lines: number, reach: handed\|session\|not-loaded, warnings: (long\|cut)[]}[]` | `core/views/instruction-files.ts#InstructionFilesView`, `#InstructionFileRow` | Identical |
| `MemoryProduct` | `id: number`, `name: string`, `riskAreas: string[]`, `repo: string \| null` | `core/views/memory-products.ts#MemoryProduct` | Identical |

### 3.6 Shared types from other areas (shape owned by another spec; listed so the name resolves)

| DTO | Mirrors | Identical |
|---|---|---|
| `Stage`, `EventType`, `Actor` | `core/events.ts` | Identical |
| `WaitingOn`, `StoredCard` | `core/record/store.ts#WaitingOn`, `#StoredCard` (zod `cardSchema`) | Identical |
| `TicketRecord`, `DroppedCriterion` | `core/record/schema.ts#TicketRecord` (zod `recordSchema`), `#DroppedCriterion` | Identical |
| `DiffLine`, `DriftLine` | `core/record/diff.ts#DiffLine` `{mark: '+'\|'-'\|' ', text}`, `#DriftLine` (+ `inPlan: boolean`) | Identical |
| `RunStep`, `CriteriaChecks`, `StepKind`, `StepStatus` | `core/run/steps.ts` | Identical |
| `StoredContext` | `core/run/schema.ts#StoredContext` | Identical |
| `TimelineKind`, `TimelineTone` | `core/views/timeline.ts` | Identical |
| `HeldItem` | `core/intake/held.ts#HeldItem` `{itemId, repo, number, title, url, author, reason}` | Identical |
| `IntakeFacts` | `core/intake/facts.ts#IntakeFacts` `{missing: string[], similar: {number, title, state}[], rounds: {round, questions, replies: string[]}[]}` | Identical |
| `NotStarted` | `core/readiness/not-started.ts#NotStarted` `{recordId, number, product, since, waitedMinutes, cause: conflict\|ci-down\|no-workflow, text}` | Identical |
| `RefinementView` | `core/refine/view.ts#RefinementView` (`RefineTurnView`, `FailedTurnView`, `PinView`, `Mark`) | Identical |
| `ConversationMessage` | `core/conversations/store.ts#ConversationMessage` `{id, role: user\|assistant, text, createdAt, files: StoredFile[]}` | Identical |
| `CommentFile` | `core/conversations/store.ts#CommentFile` (`StoredFile` + `conversationId`) | Identical |
| `RequestComment`, `CommentRole` | `core/requests/comments.ts#RequestComment` `{id, at, author, role, text, files: {id, conversationId, name, contentType}[]}`, `#CommentRole` | Identical |
| `DraftView` | `core/requests/view.ts#DraftView` `{state: open\|sent\|joined\|closed, type: string \| null, typeWord, title, fields: {key, label, value}[], missing: string[], complete: boolean, questions: RequestQuestion[], files: StoredFile[], offer, joined: {number, title, url} \| null, answer: string \| null, issueNumber: number \| null, rounds: number}` | Identical |
| `ItemHit` | `core/mirror/search.ts#ItemHit` `{id, repo, number, kind: issue\|pr, title, state: open\|closed\|merged, url, rank}` | Identical |
| `Pair`, `Shot` | `core/attachments/pairs.ts` | Identical |
| `LiveVersion` | `core/releases/live.ts#LiveVersion` `{version, notes: string \| null, at}` | Identical |
| `ReleasesView` | `core/releases/view.ts#ReleasesView` `{products: ProductRef[], product: ProductRef \| null, production: {sha, tag, at, url} \| null, staging: {sha, checks: passing\|failing\|running\|none} \| null, ready: {since: string \| null, tickets: MergedTicket[], visible: number} \| null, past: PastVersion[], notes: StoredNotes \| null, check: LastCheck \| null}` | Identical |
| `MergedTicket` | `core/releases/merged.ts#MergedTicket` `{recordId, number, title, mergedAt, visible, breaking, acceptedAt: string \| null}` | Identical |
| `PastVersion` | `core/releases/view.ts#PastVersion` `{tag, at, changes, notes, url}` | Identical |
| `StoredNotes`, `NoteItem` | `core/releases/notes-store.ts#StoredNotes` `{items: NoteItem[], internal: number, generatedAt}`; `core/releases/notes.ts#NoteItem` `{id, kind: new\|fixed, area, title: string \| null, text, tickets: number[], edited, added, removed}` | Identical |
| `LastCheck` | `core/readiness/last-check.ts#LastCheck` `{at, error: string \| null}` | Identical |
| `ReleasePanel` | `core/releases/panel.ts#ReleasePanel` `{proposal: {version: string \| null, bump}, refusal: string \| null, sha, since: string \| null, changes: number, run: ReleaseRunView \| null}`; `#RunView` (Rust name `ReleaseRunView`: `{id, version, state: running\|failed\|done\|abandoned, steps: {id, label, status, link}[], question: {text, options: RunOption[]} \| null}`) | Identical |
| `ReadinessView` | `core/readiness/view.ts#ReadinessView` `{checkedAt: string \| null, repo: string \| null, items: ReadinessItem[], gaps: number, heldUp: HeldUp, release: {mode: factory\|direct, blocked, offered}}`; `core/readiness/checks.ts#Finding`, `#Fix`, `#Change` | Identical |
| `Retro` | `core/retro/store.ts#Retro` `{id, workspace, product, from, to, label, state: RetroState, agreed: string[], opening: Opening \| null, outcome: Outcome \| null, createdBy, at}` | Date to string (`from`, `to`, `at`) |
| `RetroState`, `Proposal`, `Opening`, `Outcome` | `core/retro/schema.ts` (zod `proposalSchema`, `openingSchema`, `outcomeSchema`) | Identical |
| `DocumentReason` | `core/memory-documents.ts#DocumentReason` | Identical |
| `ForgeLimits` | `core/forge/limits.ts#ForgeLimits` (zod `limitsSchema`: `limit?`, `remaining?`, `pausedUntil?`, `pauseReason?`) | Identical |
| `PriceStatus` | `src/lib/prices.ts#PriceStatus` | Identical |
| `ChangeTable` | `lib/change-tables.ts#ChangeTable` | Identical |
| MCP tool inputs and outputs | `core/run/mcp/*` (zod strict objects; `lib-auth-api.md` 2.5) | Identical; JSON Schema from `schemars`, not ts-rs |

## 4. SPA route table

Router: React Router data mode. Root route id `root` loads row 6; a 401 from any loader redirects to `/login`. "Revalidates" = what `useRevalidator().revalidate()` re-runs after a mutation (always the active loaders: root + page); the old `revalidatePath` targets that are not on screen need nothing, because loaders run on every navigation.

| URL pattern | Component (page file to convert) | Loader calls (rows) | Guard | Mutations on the page (rows) | Revalidates | Live refresh |
|---|---|---|---|---|---|---|
| `/login` | `login/page.tsx` | 1 | Public. `signedIn` redirects to `/`. `?error=` codes `oidc`, `oidc-link`, `oidc-role` show the SSO sentences; any other value shows the password sentence | 2 | On 204 navigate to `/` (root loader runs); on 401 / 429 show the password sentence | none |
| `/auth/oidc/login`, `/auth/oidc/callback` | none (server routes 4, 5; plain `<a href>`) | none | Public | none | none | none |
| root layout (all rows below) | `(shell)/layout.tsx` + `components/AppShell.tsx` | 6 | 401 redirects to `/login` | 3, 7 | 3: navigate to `/login`. 7: navigate to `/` | `SESSION_TABLES` when `Me.holds` is non-null |
| `/` | `(shell)/page.tsx` (`components/factory/FactorySections.tsx`) | 8 (returned as a promise, `<Await>` replaces the 3 `Suspense` boundaries), 14 | `Me.productOwner` redirects to `/requests`. No `Me.current`: EmptyState `You have no Workspace yet.` | 9 (more), 10, 29 | 8, 14, 6. After 10 always revalidate (also on `moved:false`) | `BOARD_TABLES` |
| `/inbox` | `(shell)/inbox/page.tsx` | 11 | Bauherr. No Workspace: EmptyState | 12 (more), 15, 25, 26, 36 + 37 (`lib/inbox-send.ts#sendComment`) | 11, 6 | `BOARD_TABLES` |
| `/conversations` | `(shell)/conversations/page.tsx` | none (uses `Me.current.id`) | Bauherr. No Workspace: EmptyState `There is no Workspace yet.` | 41 | Navigate to `/conversations/{id}` | none |
| `/conversations/:id` | `(shell)/conversations/[id]/page.tsx` | 42 | Bauherr. 404: EmptyState `This conversation does not exist.` (link `/conversations`) | 43, 44 | 42 (the runtime refetches row 42 itself after each send) | none |
| `/insights` | `(shell)/insights/page.tsx` | 50 | Bauherr. No Workspace: EmptyState. Query `days`, `product` | none | none | none |
| `/memory` | `(shell)/memory/page.tsx` | 51 | Bauherr. No Workspace: EmptyState. Query `scope`, `product` | 52 | 51 | none |
| `/memory/retro` | `(shell)/memory/retro/page.tsx` | 53 | Bauherr. `null`: EmptyState `Connect a repository to a Product before you hold a Retro.` Query `product`, `range`, `tag`, `from`, `to`, `since`, `error` | 54 | `id`: navigate to `/memory/retro/{id}`. `error`: set query `error` and the form fields. Neither: navigate to `/memory/retro` | none |
| `/memory/retro/:id` | `(shell)/memory/retro/[id]/page.tsx` | 55 | Bauherr. 404 (no retro, or no opening): not-found page | 56, 57, 58, 59 | 55. After 59 navigate to `/memory/retro/{id}/outcome` | none |
| `/memory/retro/:id/outcome` | `(shell)/memory/retro/[id]/outcome/page.tsx` | 60 | Bauherr. 404: not-found page | 61, 62, 63, 64, 15 (`OutcomeTickets`) | Component state takes `OutcomeResult.outcome`; 64 also revalidates 60 | none |
| `/releases` | `(shell)/releases/page.tsx` | 65 | Bauherr. No Workspace: EmptyState. Query `product`, `refused` (GET form `ProductPicker`) | 66 to 71, 115 (`ReleasesCheck`) | 65. 70 with `error`: set query `refused=<message>` | none |
| `/requests` | `(shell)/requests/page.tsx` | 31 | Session (Product owner and Bauherr). `product: null`: EmptyState `Nobody has given you a Product yet. Ask your Bauherr to assign one.` Query `product`, `show` | 32 (more), 33 | 33: navigate to `/requests?product={id}` | none |
| `/requests/new` | `(shell)/requests/new/page.tsx` | 34 | Session. `workspace: null`: EmptyState `You have no Workspace yet.`; `product: null`: EmptyState `Add a Product first: a request belongs to a Product.` Query `product`, `draft` | 38, 39, 40, 44 | Component state takes `RequestState`; after 38 `navigate('/requests/new?draft={id}', {replace:true})` without reload | none |
| `/requests/:id` | `(shell)/requests/[id]/layout.tsx` + `page.tsx` | 35 | Session. 404: not-found page | 36, 37, 44 | 35 | `TICKET_TABLES` (row 120 answers 401 to a Product owner: `AutoRefresh` ignores non-ok, as today) |
| `/runs/:id` | `(shell)/runs/[id]/page.tsx` | 30 | Bauherr. Loader redirects to `/tickets/{recordId}?stage={stage}` (no `?stage` for the default: `lib/stage.ts#stageHref`). 404: EmptyState `This run does not exist.` (link `/`) | none | none | none |
| `/tickets/:id` | `(shell)/tickets/[id]/page.tsx` (`components/stage/StageView.tsx`, `components/ticket/ChatTabBody.tsx`) | 13, 14 | Bauherr. Legacy `?tab=brief` redirects to `?stage=brief`, `?tab=result` to `?stage=verify`, `?tab=activity` drops the param (`src/proxy.ts#legacyTicketUrl`). 404: EmptyState `This ticket does not exist.` (link `/`). Query `stage`, `proof`, `handoff` | 15 to 29 (24 is a search), 36 + 37 | 13, 14, 6 | `TICKET_TABLES` |
| `/settings` | `(shell)/settings/page.tsx` | none | Bauherr. Redirects to `/settings/profile` | none | none | none |
| settings layout | `(shell)/settings/layout.tsx` (`components/SettingsNav.tsx`) | none (uses `Me.admin`) | `Me.productOwner`: not-found page | none | none | none |
| `/settings/profile` | `(shell)/settings/profile/page.tsx` | none (uses `Me`) | Bauherr | 83 | 6 | none |
| `/settings/api-key` | `(shell)/settings/api-key/page.tsx` | 72 | Bauherr | 84, 85, 86, 87 | 72 | `SESSION_TABLES` |
| `/settings/audit` | `(shell)/settings/audit/page.tsx` | 73 | Admin (`Me.admin` false: not-found page). No Workspace: EmptyState. Query `actor` | none | none | none |
| `/settings/bauherren` | `(shell)/settings/bauherren/page.tsx` | 74 | Bauherr (forms only for an admin) | 98 to 103, 119 | 74 | none |
| `/settings/connections` | `(shell)/settings/connections/page.tsx` | 75 | Admin. No Workspace: EmptyState | 95, 96, 97, 76 (lookup) | 75 | none |
| `/settings/health` | `(shell)/settings/health/page.tsx` | 77 | Admin. No Workspace: EmptyState. Hash `#health` from `/settings/workspace` lands here (`LegacyAnchors`) | none | none | none |
| `/settings/models` | `(shell)/settings/models/page.tsx` | 78 | Admin. No Workspace: EmptyState | 89, 94 | 78 | none |
| `/settings/products` | `(shell)/settings/products/page.tsx` | 79 | Bauherr. No Workspace: EmptyState | none | none | none |
| `/settings/products/new` | `(shell)/settings/products/new/page.tsx` | 79 | Bauherr. Not admin: EmptyState `Ask an Admin to add one.`; no connections: EmptyState with link `/settings/connections` | 104, 76 (lookup) | `FormState.redirect` (connect page) or 79 | none |
| `/settings/products/:id` | `(shell)/settings/products/[id]/page.tsx` | 80 | Bauherr (read-only unless admin). 404: not-found page | 105 to 118, 119 | 80; `FormState.redirect` after 105 (first source: connect page) and 119 (product: `/settings/products`) | none |
| `/settings/products/:id/connect` | `(shell)/settings/products/[id]/connect/page.tsx` | 81 | Bauherr. 404: not-found page | 107, 113, 114, 116 | 81 | `SOURCE_TABLES` while `phaseOf(...) === 2` |
| `/settings/workspace` | `(shell)/settings/workspace/page.tsx` | 82 | Bauherr. No Workspace: EmptyState plus the new-Workspace form for an admin | 88, 90, 91, 92, 93 | 82, 6 | none |
| `*` | new `NotFound` element (inside the shell when signed in) | none | Any unknown path, `/admin*` included | none | none | none |
| route `errorElement` | new | none | Loader 404 renders the not-found page, except the three EmptyState texts above; loader 401 redirects to `/login`; other errors render the error page; `vite:preloadError` reloads once | none | none | none |

| Skeleton (pending UI) | Routes |
|---|---|
| `loading.tsx` kept as `HydrateFallback` / navigation pending element | `/conversations`, `/inbox`, `/insights`, `/memory`, `/releases`, `/requests/:id`, `/runs/:id`, `/tickets/:id`, `/settings/{api-key, audit, bauherren, connections, health, models, products/new, profile, workspace}` |
| None | `/`, `/requests`, `/requests/new`, `/settings/products`, `/settings/products/:id`, `/settings/products/:id/connect`, retro pages |

## 5. Role-matrix test checklist

Actors: V = no session; L = session of a locked account; PO+ = Product owner with an assignment covering the resource; PO- = Product owner without it; B = Bauherr member of the current Workspace; Bx = Bauherr or Admin asking for a resource of another Workspace than the current one; A = Admin.

| Group | Rows | V | L | PO+ | PO- | B | Bx | A |
|---|---|---|---|---|---|---|---|---|
| Public | 1, 2, 4, 5, 121 | 200 / 302 | 200 / 302 | 200 / 302 | 200 / 302 | 200 / 302 | n/a | 200 / 302 |
| Route token | 46, 48, 49, 122, 123 | by token only | by token only | by token only | by token only | by token only | n/a | by token only |
| Session | 3, 6 | 401 | 401 | 200 / 204 | 200 / 204 | 200 / 204 | n/a | 200 / 204 |
| Product-owner area | 31 to 40, 44, 45 | 401 | 401 | 2xx | 404 | 2xx | 404 | 2xx |
| Image | 47 | 404 | 404 | 200 | 404 | 200 | 404 | 200 |
| Bauherr | 7 to 30, 41 to 43, 50 to 72, 74, 79 to 87, 116 | 401 | 401 | 404 | 404 | 2xx | 404 | 2xx |
| Changes | 120 | 401 | 401 | 401 | 401 | 200 | n/a | 200 |
| Admin | 73, 75 to 78, 88 to 115, 117 to 119 | 401 | 401 | 404 | 404 | 404 | 404 | 2xx |
| MCP | 124 | 401 | 401 | 401 | 401 | 401 without a bearer | n/a | 401 without a bearer |
| MCP verbs | 125 | 405 | 405 | 405 | 405 | 405 | n/a | 405 |
| Test only | 126 | 404 without the feature | 404 | 404 | 404 | 404 | n/a | 404 |

| # | Check |
|---|---|
| 1 | The test walks the axum router: every route + method is listed in exactly one group above; an unlisted route fails the test (replaces `tests/helpers/guard-lists.ts`) |
| 2 | No response of any actor on any row has status 403 |
| 3 | Every 404 of the matrix has an empty body; every session 401 has `{"error":"Sign in first."}` except row 120 (`{"error":"unauthorized"}`) |
| 4 | PO+ on rows 35 to 37: 2xx for a record of an assigned Product; 404 for a record of another Product of the same Workspace; 404 for another Workspace |
| 5 | PO with assignment scope `products` and an empty list: 404 everywhere in the Product-owner area; row 31 answers 200 with `product: null` |
| 6 | PO on row 34: only assigned Products are offered; a `draft` of an unassigned Product is not resumed |
| 7 | PO on rows 44, 45: allowed only for the request conversation of a record they may open; any other conversation 404 |
| 8 | PO on row 33: 204 and cookie only for a readable Product, else 404 and no cookie |
| 9 | B on the Product-owner area: sees every Product of the current Workspace (`scope: workspace`), 404 outside it |
| 10 | Bx: ticket rows 13, 15 to 29 answer 404 for a record of another Workspace, also for an Admin whose current Workspace differs |
| 11 | Row 7: cookie written only for a member slug; an Admin may select any live Workspace; an archived Workspace is never selectable |
| 12 | Row 52 with scope `factory`: B gets `{error}` from `MemoryError`, A saves |
| 13 | Row 116: B allowed (`may_decide`), not Admin-only; rows 108 to 115, 117, 118: B gets 404 |
| 14 | Rows 85: revoking another account's agent key answers `{error:"No such agent key."}` |
| 15 | Rows 100 to 103, 119 (`bauherren`): not self, last Admin protected (`Add another Admin first`) |
| 16 | L: a locked account is refused on every session row and on `/mcp` (agent key and personal key); it works again when the lock ends |
| 17 | `/mcp`: agent key lists 9 agent tools and gets `instructions`; personal key lists `decide` only; agent key of an archived Workspace 401; owner who left the Workspace 401; a Product owner holds no key |
| 18 | CSRF: a cookie-authenticated `POST` with a foreign or missing `Origin` answers 404; with a non-JSON content type 415; rows 46, 122 to 124 accept requests without `Origin` |
| 19 | Token rows: wrong upload token 404, used 409, expired 410; wrong HMAC 404; wrong webhook signature 401; wrong alert secret 404 |
| 20 | Row 121 answers without a session and keeps `{ok, version, commit, startedAt}` |
| 21 | Shown-once secrets (rows 84, 86, 97, 98, 99, 118): present in `FormState.notice` of that response, absent from every later read |
