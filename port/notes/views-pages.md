# views-pages

Request pages, settings pages and the insights page: views, `insights.rs`, and the GET endpoints of api.md 2.4, 2.9 and the insights row of 2.7.

Endpoints: rows 31, 32, 34, 35, 39, 50, 72 to 79, 82. Not built: rows 80 and 81. Row 80 (`ProductPageView`) needs `readiness` (`core/readiness/{view,load,tickets,held-up}.ts`, four reads and the whole facts loader) and `alertState`; that is the readiness area, not one function. Row 81 (`ConnectView`) needs `firstLook` (`core/views/first-look.ts`), which no slice scope names. `views::product_settings` is ported and tested but no handler uses it yet.

## Defects

- Forge comment ids in the request story are `comment-{at}-{author}`, not unique when one author comments twice in the same instant. The mirror comment id would be unique.
- The `item_url` lookup joins `mirror_items` by workspace, repo and number with no `kind` condition: an issue and a pull request of one number can swap.
- The live event falls back to the epoch when a release has no `claimed_at`.
- `question_drafted` is inverted (see the views-base notes).

## Dropped

- TS `mayOpenRequest`: replaced by `auth::access::may_open_request`.
- TS `forgeCheckNames` of product settings: `settings::products::forge_check_names` exists.
- TS `sentenceOf` export.

## Reduce later

- `RequestCursor.changed_at` is a string checked for a trailing `Z`; the TS did the same by regex.
- `GatewayStatus` and `Prices` of `/settings/health` and `/settings/models` are assembled in the handler; they could move to a view.

## Borrowed

- `request_story` builds its ticket row with `load_rows` (one id) instead of the TS `ticket()`: views-ticket is not merged.
All private to `crate::views` unless said.

- `story_loads::load_comment_files`: the SQL half of `commentsOf`, `core/requests/comments.ts`.
- `story_loads::live_version_of`: `liveVersionOf`, `core/releases/live.ts`.
- `draft_state::load_draft` (`loadDraft`) and `files_of` (`filesOf`), `core/requests/store.ts`; `load_draft_view` is `draftView`, `core/requests/view.ts`. `Draft` and `load_draft` are `pub` because the handlers call them; the requests area replaces them.
- `settings_pages::agent_sessions` (pub) is `agentSessions`, `core/views/sessions.ts`, which belongs to views-board. The integrator keeps one `agent_sessions` and one `SessionRow` / `SessionState` / `SessionTicket`.
- `story_loads::load_forge_comments` and `load_product` are `loadComments` and `loadProduct` of `request-story.ts` itself: not borrowed.
- `settings_pages::load_people` and `AgentKeyView` / `AuditRow` are read functions of the settings area.
- `request_story` re-derives `status_of_row`, `screen_pairs` and `item_url` from `ticket()` because views-ticket is not merged; it should call `ticket()` once that lands.

## Deviations

- Money is micro-USD in the database and f64 USD in the views.
- `webhooks` keys of `/settings/connections` are stringified ids.
- `ViewerLogins` come from `accounts.github_login`.
- `request_story` takes `&mut PgConnection`.
- Gateway handlers build `Gateway::new(&config.gateway)` per request; there is no `AppState.gateway`.
- `/settings/connections/{id}/repositories` answers `null` when the forge fails (3 s timeout).
- `/settings/api-key` and `/settings/workspace` answer without a current Workspace (empty lists, `settings: null`).

## Integrator notes

- Merge hot spots: `api/mod.rs` (three `pub mod` and three `.merge` lines in `session_routes`), `views/mod.rs` (nine `pub mod` lines).
- `SessionRow` and `NamedRef` are generated TS names that may collide with views-board's `SessionRow`.
- Needs: views-ticket (replace the borrowed row in `request_story`), readiness and alerts (row 80), first-look (row 81).
- `GET /api/requests/{id}` and `/api/requests/new` hold their pooled connection once and run the access checks on it: a handler that takes a second connection from the pool while holding one can exhaust the pool.
