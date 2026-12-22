# Design: the Vite single-page app (`web/`)

Binding input: `port/DECISIONS.md` ("API and UI"), `port/design/api.md`. Paths are relative to `web/` unless they start with `apps/`.
State: every page of `api.md` section 4 is converted; `tsconfig.unconverted.json` is deleted because its list is empty.

## 1. Layout

| Path | Holds |
|---|---|
| `index.html`, `public/theme.js` | Entry page; the theme script is a file because the CSP forbids inline scripts (the one `.js` file) |
| `vite.config.ts` | React plugin, Tailwind 4 plugin, `@/` = `src/`, dev proxy of `/api`, `/mcp`, `/auth` to `http://localhost:3000`, build to `dist/` with hashed files in `dist/assets/` |
| `scripts/tokens.ts` | Writes `src/tokens.css` and `src/typography.css` from `docs/design/tokens.json`; runs before `dev`, `build`, `test` |
| `src/main.tsx` | Creates the browser router, wires `api/navigate.ts`, renders `RouterProvider` and the toaster, reloads once on `vite:preloadError` |
| `src/router.tsx` | The route table (`routes`); every page is a lazy module |
| `src/routes/**` | One module per URL, named like the old page file (`routes/tickets/[id]/page.tsx`); exports `loader` and `Component` |
| `src/routes/shell.tsx` | Shell loader, contexts, `AppShell`, the pending skeletons |
| `src/api/client.ts` | `api.get`, `api.post`, `api.upload`, `ApiError`, `NotFound` |
| `src/api/session.ts` | `loadMe` middleware, `meOf`, `adminOf`, `queryOf`, `idOf`, `orNull` |
| `src/api/actions/<area>.ts` | One function per former server action (79), same name and arguments |
| `src/api/types/{pages,results,requests,forms}.ts` | The "New" DTOs of `api.md` 3.1 to 3.4 |
| `src/api/types/{views,shared}.ts` | Re-exports of the catalogue names of `api.md` 3.5 and 3.6 |
| `src/core/**`, `src/lib/**` | Pure TypeScript copied from `apps/server/src/core` and `src/lib`, reduced to the exports the UI imports; ts-rs output replaces the type-only files later |
| `src/components/**`, `src/hooks/**` | Moved unchanged apart from the recipe below |
| `tests/**` | happy-dom tests, `bun test` |

## 2. Conversion recipe

| Next.js | Here |
|---|---|
| `async` page with `searchParams`, `params` | `export function loader({ request, params, context })` calls the endpoint with `queryOf(request, 'a', 'b')`; `export function Component()` reads `useLoaderData<typeof loader>()`. Query values the component itself needs come from `useSearchParams()` |
| `currentWorkspace()`, `requireBauherr()`, `isAdmin(user)` in a page | Loader: `meOf(args)` (set by the root middleware before any loader runs). Component: `useMe()` |
| "You have no Workspace yet." | Loader returns `null` when `meOf(args).current` is null and does not call the endpoint; the component renders the `EmptyState` |
| `notFound()` | `throw new NotFound()`; a 404 of the API throws the same. The route `errorElement` (`routes/error.tsx`) renders the not-found page inside the shell |
| EmptyState instead of not-found (ticket, run, conversation) | Loader ends with `.catch(orNull)` |
| `redirect()` in a page | `return redirect(...)` in the loader |
| Layout `BauherrOnly` / `AdminOnly` | Pathless layout route in `router.tsx`; admin loaders also start with `adminOf(args)` so the endpoint is not called |
| `loading.tsx` | `PendingOutlet` in `routes/shell.tsx`: while a navigation to another path is pending, the skeleton of the target replaces the outlet |
| Server action | Function in `api/actions/<area>.ts`. It calls `revalidate()` where the action called `revalidatePath`, and `navigateTo()` where it called `redirect`; components keep their calls |
| Settings form (`useActionState`, `FormState`) | Action `(prev, formData) => FormState`; the body is JSON keyed by field name, `workspaces`, `products`, `riskAreas` are lists, the field `id` moves into the path; `FormState.redirect` navigates, `saved` revalidates |
| Upload | Unchanged: `components/conversation/conversation-api.ts` posts the raw file with `Content-Type` and `X-File-Name`; `api.upload` does the same for new code |
| `next/link` | `@/components/Link` (`href`, `scroll={false}` = `preventScrollReset`); `useLinkStatus` from the same file |
| `useRouter().push`, `.replace` | `useNavigate()` |
| `router.refresh()` | `useRevalidator().revalidate()` |
| `usePathname()` | `useLocation().pathname` |
| `next/font` | `src/fonts.css` and two preload links in `index.html` |
| Async server component | Client component: `TicketRef`, `RefText` read `useTicketRefs()`; `FactoryCapacity`, `FactoryActions`, `FactoryBody` read the board promise with `use()`; `StageView`, `ChatTabBody` take `steer` and `builtShape` from `TicketPage`; `ReleaseSection` takes `ReleasesPageView` |
| Test that mocked `next/navigation` | `tests/helpers/router.ts`: `inRouter(element, path)` |

Live refresh is unchanged: `AutoRefresh` polls `GET /api/changes?tables=…` every 5000 ms, waits out a 1500 ms quiet window after a key or pointer event, then revalidates.

## 3. Unconverted pages

None.

## 4. Endpoints the UI calls

All are rows of `api.md`.

| Caller | Paths |
|---|---|
| Root middleware, shell loader | `GET /api/me`, `GET /api/refs` |
| Login | `GET /api/auth/config`, `POST /api/auth/login`, `POST /api/auth/logout`, `<a href="/auth/oidc/login">` |
| Shell | `POST /api/workspace/select`, `GET /api/changes` |
| Board | `GET /api/board`, `GET /api/board/lanes/{stage}`, `POST /api/board/move` |
| Inbox | `GET /api/inbox`, `GET /api/inbox/more`, `POST /api/tickets/{id}/steer`, `POST /api/tickets/{id}/steer/undone` |
| Ticket | `GET /api/tickets/{id}`, `POST /api/tickets/{id}/{decide, archive, discard, restore, refine/answer, refine/pin, refine/retry, relations, relations/remove, run/steer, run/stop, run/restart}`, `GET /api/tickets/{id}/relations/candidates`, `GET /api/runs/{id}`, `GET /api/attachments/{id}` (image and mockup source) |
| Requests | `GET /api/requests`, `GET /api/requests/more`, `POST /api/requests/product`, `GET /api/requests/new`, `GET /api/requests/records/{recordId}`, `POST /api/requests/records/{recordId}/{conversation, comments}`, `POST /api/requests`, `GET /api/requests/{id}`, `POST /api/requests/{id}` |
| Conversations | `POST /api/conversations`, `GET /api/conversations/{id}`, `POST /api/conversations/{id}`, `POST /api/conversations/{id}/files`, `GET /api/conversations/{id}/files/{fileId}` |
| Insights, memory | `GET /api/insights`, `GET /api/memory`, `POST /api/memory/document` |
| Retro | `GET /api/retros/start`, `POST /api/retros`, `GET /api/retros/{id}`, `POST /api/retros/{id}/{opening, messages, accept, outcome, apply}`, `GET /api/retros/{id}/outcome`, `POST /api/retros/{id}/outcome/{changes/decide, changes/edit, tickets/decide}` |
| Releases | `GET /api/releases`, `POST /api/releases/{product}/{notes/write, notes/edit, notes/add, notes/remove, start, answer}` |
| Settings reads | `GET /api/settings/{api-key, audit, people, connections, health, models, products, workspace}`, `GET /api/settings/products/{id}`, `GET /api/settings/products/{id}/connect`, `GET /api/settings/connections/{id}/repositories` |
| Settings writes | Rows 83 to 119 of `api.md`, one function each in `api/actions/settings.ts` |

Not called by the UI: row 46 (agents upload), rows 48 and 49 (their URLs arrive inside server data), rows 121 to 126.

## 5. Deviations from `api.md`

| Topic | `api.md` | The UI | Reason |
|---|---|---|---|
| `RetroView` | No `opening` | Needs `opening: Opening` | The thread shows the figures (`retro/Preparing.tsx`) before the first message exists, so `entries[0].opening` is not there yet |
| `GET /api/refs` | Loaded by `/` and `/tickets/:id` | Loaded once by the shell loader for a Bauherr with a Workspace, revalidated with it | `RefText` and `TicketRef` are used on every Bauherr page (inbox, releases, retro) |
| `GET /api/me` | Root loader | Root middleware on every navigation and revalidation; the root loader returns its value and re-runs on revalidation only | Page loaders need the role and the Workspace before they call an endpoint |
| Sign-in return | Navigate to `/` | A 401 goes to `/login?next=<path>`; after sign-in the browser loads `next` (same-origin paths only) | The page a person asked for survives the sign-in |
| Sign-in, sign-out, Workspace switch | Router navigation | Full page load (`location.assign`) | Drops every cached loader value of the former session |
| Forge hold banner | Awaited before the board | Part of the board promise, appears with the board | `forgeHolds` is a field of `FactoryView` |
| `moreRequests` | Server knows `staff` | The page passes `RequestsView.staff` | The rows render in the browser |
| Skeletons | Per `loading.tsx` | Shown on a change of path only, not on a change of query; retro pages have none | Matches the table in `api.md` section 4 |
| Non-2xx with `ApiErrorBody` | Listed per row | Thrown as `ApiError` (message = the `error` sentence); in a loader or a form action the error element shows it | Same as a thrown server action before |

## 6. Dates and Maps

The API sends ISO strings and plain objects. Changed for that:

| File | Change |
|---|---|
| `src/core/views/refs.ts`, `components/RefTextView.tsx`, `components/TicketRef.tsx` | `TicketRefs.byId` and `byMention` are objects; index access replaces `Map.get` |
| `src/core/views/rows.ts`, `components/request/RequestRows.tsx` | `enteredAt`, `endedAt`, `createdAt`, `changedAt` are strings; `.toISOString()` removed |
| `src/core/retro/store.ts`, `components/retro/StartForm.tsx` | `Retro.from`, `to`, `at` and the preview range are strings; `.toISOString()` removed |
| `src/core/views/card-meta.ts`, `src/core/views/time-split.ts` | `StageEvent.at`, `createdAt`, `doneAt` are strings (types only) |
| `routes/settings/connections/page.tsx` | `webhooks[id]` replaces `Map.get` |
| `routes/memory/page.tsx` | The author email arrives on each version (`authorEmail`); the people `Map` is gone |
| `routes/memory/retro/[id]/page.tsx` | `titles` arrives as an object |
| `routes/page.tsx` | `forgeHolds[].until` arrives as a string |
| `components/factory/SomedayLine.tsx` | Uses `href` from the server |
| `components/connect/AgentKeyTable.tsx` | `lastUsedAt`, `revokedAt` are `string \| null` |
| `tests/helpers/ticket-source.ts`, `tests/request-rows.test.ts`, `tests/ticket-ref-text.test.ts` | Fixtures use objects and strings |

## 7. Left in `apps/server`

| What | Files |
|---|---|
| Server actions, replaced by the Rust handlers | 20 files under `apps/server/src/app/(app)/(shell)/**` (`*actions.ts`, `steer.ts`, `alerts.ts`, `lane-actions.tsx`, `more-actions.tsx`) |
| Server-only helpers of the pages | 36 files under `apps/server/src/app/(app)/lib/` |
| OIDC routes | `apps/server/src/app/(app)/auth/oidc/**` (3 files) |
| Tests of UI code outside `tests/ui` | `apps/server/tests/{conversations,lint-ui-rules,ticket-words}.test.ts` and 7 under `tests/core/` import files that moved; `checks-panel`, `factory-lib`, `hold-strip`, `memory-editor`, `ticket-ref-text` are copied to `web/tests` |
| Scripts | `apps/server/package.json` still calls `scripts/tokens.ts`, which moved to `web/scripts/`; `scripts/registry-lock.ts` reads `registry.lock.json`, which moved to `web/` |
