# Research: spa-frontend (Next.js 16 -> Vite SPA served by axum)

Date 2026-12-22. Versions verified against crates.io API and registry.npmjs.org on this date.
Repo facts (apps/server/src): 22 files use `'use server'` (69 actions), 42 use `next/link`, 58 use `next/navigation`, 0 use `next/image`, 1 uses `next/font` (local fonts), 10 use `next/headers`/`next/server`, 5 use `useActionState`/`useFormStatus`/`useOptimistic`, 1 `<Suspense>` page (factory board, 3 boundaries). Chat = `useExternalStoreRuntime` with `isRunning:false` (request/response, no token streaming today). Live refresh = `AutoRefresh` polling `/api/changes` every 5 s then `router.refresh()`. Tests: 289 files under `tests/` via `bun test` (UI tests with happy-dom preload in `tests/ui`).

## Decision table

| Need | Pick | Version | Why | Rejected |
|---|---|---|---|---|
| Bundler/dev server | Vite | vite@8.4.5 (2026-12-21) | Standard SPA tool; React Router 8 needs Vite 7+; dev proxy built in | webpack/Next export (keeps Next) |
| React plugin | @vitejs/plugin-react | 6.4.0 (2026-12-22) | Official | - |
| CSS | @tailwindcss/vite | 4.3.5 (2026-11-06) | Same Tailwind 4 as today (4.3.4), no postcss file | postcss path |
| Router | React Router, data mode (`createBrowserRouter`) | react-router@8.5.5 (2026-12-16) | One package (react-router-dom removed in v8). Loader + action + auto revalidation map 1:1 onto "RSC page + server action + router.refresh()". `<Link>`, `useSearchParams`, `redirect`, `useRevalidator` cover the next/* APIs in use. Promises returned from loaders + `<Await>` replace the Suspense-streamed board | TanStack Router 1.171.0: better type-safe search params, but second paradigm, needs TanStack Query to match revalidation, bigger rewrite of 58 `next/navigation` files |
| Data fetching | Router loaders (no TanStack Query) | - | Pages are `force-dynamic` today, i.e. always fresh; no client cache wanted. Fewer deps | @tanstack/react-query 5.108.9: only worth it if long-lived client cache or optimistic lists are needed; add later per page |
| Mutations | Typed `fetch` call + `useRevalidator().revalidate()`, or RR `<Form method=post>` + route `action` for plain forms | - | 69 server actions become 69 JSON endpoints; component diffs stay small | RR actions everywhere (rewrites every component call site) |
| Live refresh / streaming | One SSE endpoint `GET /api/events`, browser `EventSource` | axum@0.8.9 `response::sse` | Cookie auth works (same origin), auto-reconnect, replaces 5 s polling. Event "changed{table}" -> `revalidate()` | WebSocket (more code); fetch-stream (no auto-reconnect) |
| assistant-ui runtime | Keep `useExternalStoreRuntime` | @assistant-ui/react@0.15.45 (2026-12-22) | Already used, zero change. Token streaming later = push SSE events into the same store with `isRunning:true`. Wire format stays ours | `useDataStreamRuntime` (@assistant-ui/react-data-stream 0.12.44): couples Rust to the Vercel AI-SDK wire format (auto-detects `x-vercel-ai-*` header, falls back to UI-message-stream), no human-in-the-loop tools. `useLocalRuntime` (async generator `run`): runtime owns state, conflicts with server-owned history |
| Rust -> TS types | utoipa + utoipa-axum -> openapi.json -> openapi-typescript (+ openapi-fetch) | utoipa@6.0.0 (2026-09-22), utoipa-axum@0.3.0 (2026-09-22), openapi-typescript@7.13.0 (2026-02-11), openapi-fetch@0.17.0 | Types AND paths/methods/params checked at compile time on the TS side; 69 endpoints = drift risk is in paths, not only DTOs. Routes are registered through the same `routes!` macro, so spec cannot miss a route | ts-rs@12.0.1 (2026-01-31): least setup, DTO types only, hand-written URLs stay unchecked; good fallback if utoipa annotations feel heavy. specta: stable is 1.0.5, v2 only rc (2.0.0-rc.29, 2026-12-08), no |
| Static serving | `tower_http::services::ServeDir` from disk | tower-http@0.7.1 (2026-08-31), features `fs`,`compression-full`,`set-header` | `.fallback(ServeFile)` gives index.html with 200; no extra crate; SPA bundle is a directory copied into the image | rust-embed@8.14.0 (2026-11-11): single binary, but another dep + rebuild of Rust for every UI change; take it only if "one file" deploy is required |
| SSE helpers | `tokio-stream` + `futures-util` (already in tree) | tokio-stream@0.1.19 | `BroadcastStream` -> `Sse` | async-stream@0.3.6 (last release 2024-10): not needed |
| Package manager / unit tests | Keep bun (install, scripts) and `bun test` + happy-dom + @testing-library/react | bun@1.5.0 | 289 tests exist, preload works, one runner for TS | vitest@5.1.2: second runner for no gain. Vite itself still runs on Node 24 (engines stays) |
| Fonts | Local woff2 via `@font-face` in CSS, `<link rel=preload as=font crossorigin>` in index.html | - | Today's fonts are already local files | @fontsource (new dep) |
| Images | plain `<img>` | - | 0 `next/image` uses | - |

## Replacement map for next/*

| Next | SPA |
|---|---|
| `next/link` | `Link` from `react-router` |
| `useRouter().push/replace` | `useNavigate()` |
| `router.refresh()` | `useRevalidator().revalidate()` |
| `usePathname`, `useSearchParams` | `useLocation`, `useSearchParams` (setter, not read-only) |
| `redirect()` / `notFound()` in server code | loader `throw redirect('/login')` / `throw new Response(null,{status:404})` + `errorElement` |
| `'use server'` action | `api.POST('/api/...')`; the Rust handler owns authz |
| `useActionState` (5 files) | `useState` + `await api...`, or RR `useFetcher` |
| `next/headers` cookies/headers | Rust only. `bauherr-ws` (workspace) cookie set by `POST /api/workspace/select`; session cookie httpOnly set by Rust |
| `export const metadata` / `<head>` | React 19 `<title>` inside the route component |
| `next/font` | `@font-face` |
| root layout inline theme script | `/theme.js` external file (CSP, below) |
| `next/dynamic`, `loading.tsx` | `lazy` route modules (`lazy: () => import(...)`), `HydrateFallback`/pending UI |
| `'use client'` | delete (codemod); harmless if left |
| Auth guards (`requireBauherr`, 404 for PO) | Rust API returns 401/404; root loader calls `/api/me`, redirects to `/login` on 401 |
| `/auth/oidc/*` route handlers | Rust routes, same URLs, not SPA |

## Sketches

Vite config (`web/vite.config.ts`):
```ts
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwind from '@tailwindcss/vite'
import { fileURLToPath } from 'node:url'

export default defineConfig({
  plugins: [react(), tailwind()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  build: { modulePreload: { polyfill: false } }, // no inline script -> strict CSP
  server: {
    proxy: { '/api': 'http://127.0.0.1:3000', '/auth': 'http://127.0.0.1:3000' },
  },
})
```
Dev: `cargo run` (:3000) + `bun run dev` (:5173). Open :5173 only, so cookies stay same-origin (set the OIDC public URL to :5173 in dev).

Router (`web/src/router.tsx`):
```tsx
import { createBrowserRouter, redirect } from 'react-router'
import { api } from './api'

export const router = createBrowserRouter([
  {
    id: 'root',
    path: '/',
    loader: async () => {
      const { data, response } = await api.GET('/api/me')
      if (response.status === 401) throw redirect('/login')
      if (!data) throw response
      return data
    },
    lazy: () => import('./shell'),
    errorElement: <ErrorPage />,
    children: [
      { index: true, lazy: () => import('./pages/board') },
      { path: 'tickets/:id', lazy: () => import('./pages/ticket') },
    ],
  },
  { path: '/login', lazy: () => import('./pages/login') },
])
```
Streamed board (replaces 3 Suspense boundaries):
```tsx
export const loader = ({ request }: LoaderFunctionArgs) => {
  const q = new URL(request.url).searchParams
  return { body: api.GET('/api/board', { params: { query: Object.fromEntries(q) }, signal: request.signal }) }
}
// component: <Suspense><Await resolve={body}>{(r) => <Board data={r.data} />}</Await></Suspense>
```
Typed client:
```ts
import createClient from 'openapi-fetch'
import type { paths } from './schema' // generated
export const api = createClient<paths>({ credentials: 'same-origin', headers: { 'X-Bauherr': '1' } })
```
Generation (CI diffs the output):
```
cargo run -p bauherr -- openapi > web/openapi.json
bunx openapi-typescript web/openapi.json -o web/src/schema.d.ts
```
Rust handler + spec:
```rust
#[derive(Serialize, ToSchema)]
struct Me { id: i64, name: String }

#[utoipa::path(get, path = "/api/me", responses((status = 200, body = Me), (status = 401)))]
async fn me(user: User) -> Json<Me> { /* ... */ }

let (api, spec) = OpenApiRouter::new()
    .routes(routes!(me))
    .routes(routes!(move_card))
    .with_state(state)
    .split_for_parts();
```
(`spec.to_pretty_json()` for the `openapi` subcommand. Do not serve Swagger UI in prod.)

SSE (`GET /api/events`):
```rust
async fn events(user: User, State(s): State<AppState>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = s.changes.subscribe(); // tokio::sync::broadcast of {table, workspace}
    let stream = BroadcastStream::new(rx)
        .filter_map(move |m| m.ok().filter(|c| c.workspace == user.workspace))
        .map(|c| Ok(Event::default().event("changed").json_data(c).expect("serializes")));
    Sse::new(stream).keep_alive(KeepAlive::default())
}
```
Client:
```tsx
function useLiveRefresh(tables: string[]) {
  const { revalidate } = useRevalidator()
  useEffect(() => {
    const es = new EventSource('/api/events')
    let t: ReturnType<typeof setTimeout>
    es.addEventListener('changed', (e) => {
      if (!tables.includes(JSON.parse(e.data).table)) return
      clearTimeout(t); t = setTimeout(revalidate, 300) // keep the "user is interacting" guard from AutoRefresh.tsx
    })
    return () => { es.close(); clearTimeout(t) }
  }, [tables.join(), revalidate])
}
```
Serving (axum):
```rust
let spa = ServeDir::new(&dist)
    .precompressed_gzip().precompressed_br() // only if build emits .gz/.br; else rely on CompressionLayer
    .fallback(ServeFile::new(dist.join("index.html"))); // fallback keeps 200; not_found_service forces 404

let app = Router::new()
    .nest("/api", api.fallback(|| async { StatusCode::NOT_FOUND })) // unknown /api must not return index.html
    .merge(auth_routes)
    .nest_service("/assets", ServeDir::new(dist.join("assets")).precompressed_br()) // real 404, no HTML fallback
    .fallback_service(spa)
    .layer(CompressionLayer::new())
    .layer(SetResponseHeaderLayer::if_not_present(CONTENT_SECURITY_POLICY, csp));
// per-path Cache-Control via a small middleware: /assets/* "public, max-age=31536000, immutable"; index.html + theme.js "no-cache"; /api/* "no-store"
```
CSP:
```
default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:;
font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'
```
CSRF: session cookie `SameSite=Lax`, mutations accept only `application/json` plus header `X-Bauherr`, checked in an axum extractor (no CORS layer at all; same origin).

## Pitfalls

- Stale deploy: old index.html asks for deleted hashed chunk. With a fallback, the server would answer index.html (200, HTML as JS). Hence `/assets` is a separate `ServeDir` without fallback, and the SPA listens for `vite:preloadError` and reloads once.
- `ServeDir::not_found_service` forces status 404; use `.fallback` for SPA routes.
- Unknown `/api/*` must 404 as JSON, never index.html. Mount API before the SPA fallback.
- `style-src 'unsafe-inline'` is needed: CodeMirror (style-mod) and Mermaid inject styles at runtime; a nonce is impossible with static HTML. Keep Mermaid `securityLevel: 'strict'`. Scripts stay strict: no inline script, so the theme script becomes `/theme.js` (blocking, in `<head>`, avoids flash) and Vite's modulepreload polyfill is off. Attachment previews need `blob:` in `img-src`.
- SSE: HTTP/1.1 allows 6 connections per origin; open exactly one EventSource per tab (context provider, not per component). Reverse proxy must not buffer (`X-Accel-Buffering: no` / traefik flush) and must not compress `text/event-stream` (tower-http's default predicate skips it; verify with a test). `EventSource` cannot set headers: cookie auth only. Filter events by workspace server-side.
- Loaders run on every navigation and revalidation after every action; keep each endpoint cheap, and pass `request.signal` to fetches so superseded navigations cancel.
- Server actions returned values/redirects inside one request; as JSON endpoints each must return the data the UI needs (or the UI revalidates). 69 endpoints x authz: put the authz in one axum extractor per role (`Bauherr`, `Admin`, `Person`) so a missed check is a compile error, not a code review item. 404-instead-of-403 behavior of `requireBauherr` must be kept.
- openapi-typescript: `Option<T>` becomes `T | null` and may or may not be required; use `--default-non-nullable false` consistently and `#[serde(skip_serializing_if)]` deliberately. `i64` becomes `number` (fine below 2^53, ids here are serial). Internally tagged serde enums map to `oneOf` with discriminator; check each once. utoipa needs its `chrono`/`uuid`/`time` feature flags matching the crates used by sqlx.
- `'use server'` actions currently also revalidate cache tags; with no cache, nothing to port, but check places that relied on `revalidatePath` for sibling pages (loader revalidation handles the current route tree only).
- Playwright e2e keeps working unchanged if it targets the Rust binary serving `dist`; the `fake-*-model.ts` e2e hooks move to Rust env switches.
- React Router 8 is ESM-only, requires Node 22.22+, React 19.2.7+, Vite 7+ (all met: react 19.3.1, node 24). Do not use framework mode (`@react-router/dev`): it adds a Vite plugin layer and server conventions we do not need.
- `bun test` + happy-dom: components importing `react-router` need a `MemoryRouter`/`createMemoryRouter` wrapper in tests; `next/*` module mocks in existing UI tests must be deleted. Not verified here: that Vite 8 under `bun run` works without `--bun` quirks; run `bun run build` in CI early to confirm.
- Not verified: utoipa-axum 0.3.0 `routes!` + `with_state` ordering (docs page shows only the `routes`/`split_for_parts` example); compile a 3-route spike first.

## Sources
- https://remix.run/blog/react-router-v8 (v8: Vite 7+, ESM-only, three modes kept)
- https://www.assistant-ui.com/docs/runtimes/custom/overview and /data-stream.md, /local.md (runtime options, wire formats)
- https://docs.rs/tower-http/0.7.1/tower_http/services/struct.ServeDir.html (fallback vs not_found_service)
- https://docs.rs/axum/0.8.9/axum/response/sse/index.html
- https://docs.rs/utoipa-axum/0.3.0/utoipa_axum/
- https://crates.io/api/v1/crates/{axum,tower-http,rust-embed,ts-rs,specta,utoipa,utoipa-axum,tokio-stream,async-stream}; https://registry.npmjs.org/{react-router,vite,...}
