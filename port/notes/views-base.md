# Port notes: views-base

Slice: `crates/server/src/views/` (shared foundation), `crates/server/src/api/refs.rs`, tests `crates/server/tests/views_{rows,loads,refs}.rs`, test world `crates/server/tests/views_support/`.
TypeScript: `core/views/{sql,rows,totals,attachments,time-load,relations,refs}.ts`; the shared half of the import graph (below).

## What exists (public API)

| File | Items |
|---|---|
| `views/rows.rs` | `RowFilter { workspace, product, now, history: History, ids, without }` (+ `new`, `product`, `with_ids`), `History::{Week, All}`, `TicketRow` (`FromRow`, `is_live`, `no_session_view`; internal, not serialisable), `TicketRowView` (DTO, TS, `From<&TicketRow>`: the `TicketRow` of api.md, `product: {id, name}`, `type`, ISO strings, `moves: MoveView[]`), `MoveView`, `ProductRef`, `LiveRun`, `Adopted`, `Criteria` (DTOs, TS), `NoSession` (DTO, TS), `ClosedAs` (= core `Closed`), `closed_as_of`, `load_rows`, `bind_filter::<O>(sql, &filter)` (any `FromRow` output, so lane totals, inbox keys and request counts bind the six parameters too), macros `rows_sql!()` and `row_order!()` |
| `views/sql.rs` (`pub(crate)`) | macros `live_sql!`, `live_run_sql!`, `terminal_list!`, `accepted_list!`, `accepting_list!`, `move_list!`, `entry_table!`, `stuck_sql!`, `scope_sql!(ws, product)`, `ago_sql!(now, interval)`, `no_session_sql!(now)`, `plan_step_sql!`, `silent_sql!(now)`; unit tests pin the lists to the core constants |
| `views/totals.rs` | `Totals` (DTO, TS), `load_totals(db, &filter)` |
| `views/attachments.rs` | `AttachmentView` (DTO, TS), `load_mockups`, `load_run_mockups`, `load_run_attachments`, `read_image` -> `StoredImage` |
| `views/time_load.rs` | `load_tickets(conn, ids, now)`, `done_record_ids`, `done_tickets(conn, workspace, product, now, days)` -> core `TicketData` |
| `views/relations.rs` | `RelatedTicket`, `Parts`, `Parent`, `CardRelations` (DTOs, TS), `RelationItem`, `Edge`, `relations_by_record(edges, items)` (pure), `load_relations(db, workspace)`, `stage_word` |
| `views/refs.rs` | `TicketRef`, `TicketRefsView` (DTOs, TS), `Sigil`, `TicketRefsView::resolve`, `load_ticket_refs(db, workspace)` |
| `views/paging.rs` | `PageQuery` (an extractor; an unparsable query string such as a repeated key is an empty 404), `PageQuery::page::<Cursor>(default_limit)` -> `Page { limit, cursor }` (404 outside 1..1000 or on a malformed cursor), `next_cursor(items, limit, cursor_of)` (set only for a full page), `MAX_WINDOW` |
| `views/error.rs` | `store_error(StoreError) -> ApiError`: not found and no access 404, version conflict and run conflicts 409 with the sentence, refused input 400 (`MemoryInvalid` and `NotAllowedToChangeMemory` too: their sentence is the `{error}` of api.md 5 check 12; only `MemoryNotFound` is 404), corrupt row / db / no random 500 |
| `api/refs.rs` | `GET /api/refs` (row 14), `Bauherr`, no current Workspace 404 |
| `tests/views_support` | `seed(&app) -> Seeded` (see its doc table), `record`/`Spec`, `run`/`RunSpec`, `mirror_item`/`Item`, `relation`, `agent_session`, `attachment`, `happy_path`, `ev`/`ev_with`, `ago`, `HOUR`, `DAY`, `PNG` |

How a later slice builds on `rows_sql!`: the statement binds `$1` Workspace, `$2` Product (null = all), `$3` now, `$4` history is all, `$5` ids (null = no limit), `$6` without; `bind_filter` binds exactly these and the caller adds `$7` and up. Wrap it: `concat!("SELECT q.* FROM (", rows_sql!(), ") q WHERE ... ORDER BY ", row_order!())`. Nested macros are called by `$crate::views::sql::...` path inside `rows_sql!`, so a user needs no imports. SQL stays `&'static str` (sqlx 0.9 `SqlSafeStr`).

Left to the groups (not shared across them): `status.ts`, `card-meta.ts`, `timeline.ts`, `labels.ts` and the other pure files are in `bauherr_core::views`; `ticket-parts.ts`, `ticket-relations.ts`, `positions`, `run-feed` loaders: views-ticket; `board`, `lanes`, `inbox`, `stats`, `stays`, `holds`, `owner`, `capacity`, `sessions`, `someday`: views-board; `request-*`, `insights-page`, `model-cost-view`, `product-settings`, `first-look`, `instruction-files`, `memory-products`: views-pages. `request-story` calls `ticket()` of views-ticket: **views-pages builds the request story (api.md rows 35 to 37) only after views-ticket is merged**; the base does not port `ticket.ts`.

## Defects (ported as they are)

- `rows.rs`: `question_drafted` is true when NO question write finished after the last ask (name inverted, as in the TS and `core-views-runs.md`). Fix: rename to `question_posted` with the opposite value and flip `status_of`'s use.
- `rows.rs`: a non-live row without a terminal event reads `ended: closed`, `closed_as: None` (`views/status` defect in `core-views-runs.md`). Test `a_ticket_ended_without_a_terminal_event_...` pins it.
- `rows.rs`: `LEFT JOIN stage_runs` on queued/claimed assumes one live run; the new schema enforces it with `stage_runs_one_live_per_record_idx`, so the assumption now holds.
- `time_load.rs`, `refs.rs`, `rows.rs`: the mirror title join has no `kind` condition (TS the same). It is safe only while `mirror_items` is unique per `(workspace_id, repo, number)`, which also means a GitLab issue `#5` and merge request `!5` cannot both be mirrored. Fix: add `kind` to that unique key and to the joins.
- `attachments.rs` `load_mockups`, `load_run_*`: not scoped by Workspace (TS the same); the callers authorize by record or run id first.

## Borrowed

Nothing is borrowed in the base. Three read functions are imported by two groups each and their areas are empty; the base does not host them (about 170 lines of `classify` and the not-started loader belong to intake and readiness):

- `classifiedIn` (`views/classified.ts`, from `intake/candidates.ts` `classify`): views-board (`board.ts`) and views-pages (`first-look.ts`).
- `loadNotStarted` (`readiness/not-started.ts`): views-board (`holds.ts`) and views-ticket (`ticket.ts`).
- `commentsOf`: views-ticket (`ticket.ts`) and views-pages (`request-story.ts`).

Decision for the orchestrator: the group that merges first hosts the private copy as `pub(crate)` in its views module and lists it under "Borrowed"; the others import it, or the owning slice (intake, readiness, requests) lands first.

## Dropped

- `classified.ts` is not ported here; see Borrowed.
- `sql.ts` constants `STAGE_ENTRY`, `TERMINAL_EVENTS`, `DAY_MS`, `AGENT_SILENCE_MS`, `list`, `ENTRY_TABLE` as values: they live in `bauherr_core::views::stages` and as literal fragments in `sql.rs`.
- `rowSchema`, `edgeRow`, `refRow` and the other zod row parsers: `FromRow`.
- `Fragment`, `queryRows`: replaced by `bind_filter`.

## Reduce later

- `views/sql.rs` repeats the event lists as SQL literals (a test pins them to the core constants); a bound `unnest($types)` array would remove the copy but then fragments could not be `concat!`ed (medium).
- `RowFilter.history` is a two-value enum used by `requests.ts` and `chunks.test` only (medium).
- `TicketRow.no_session` is a `(Role, DateTime)` pair next to the DTO `NoSession` (low).
- `done_record_ids` is public for the pages slice only (low).

## Deviations from the TypeScript

- Statement parameters instead of interpolated fragments: `$5::bigint[] IS NULL OR r.id = ANY($5)` for `ids` (an empty list matches nothing, as `AND false`), `NOT (r.id = ANY($6))` for `without`.
- Windows are exact hours (`interval '168 hours'`, `'720 hours'`, `'10 minutes'`) from the bound `now`, as the TS did with milliseconds; not calendar days.
- Cost: `stage_runs.cost_micro_usd` / 1e6 as f64 USD, kept only with `cost_source = 'gateway'` (`measured_cost`).
- `attachments.content` is `bytea`: `read_image` sniffs the bytes directly (no base64). `StoredImage.product` and `.record` are plain ids (the columns are NOT NULL now). `byte_size` is nullable: read as 0.
- `refs.rs` takes the forge from `records.source_forge` (not `data->source->forge`) and orders the union (`via_pull`, `id`, `repo`, `number`) so a pull request that closes two Tickets resolves the same way every time. `TicketRefsView` maps are `BTreeMap<String, _>` (JSON object, keys are record ids as text).
- `relations_by_record` takes `&[RelationItem]` (not a map); `Parent` flattens `RelatedTicket` plus `parts`, as the TS intersection type.
- `time_load::load_tickets` takes `&mut PgConnection` (three statements) and returns `StoreError` (a corrupt event is `CorruptRecord` with the sentence of `store::events`).
- `GET /api/refs` lives in `api/refs.rs`, not `api/tickets.rs` (api.md names `api::tickets` for row 14): views-ticket owns `tickets.rs`; move the route there if wanted.
- Test world: `tests/views_support` is a `mod` of each test file (`mod common; mod views_support;`), it uses `crate::common`.

## Integrator notes

- `crates/server/src/views.rs` became a directory `views/`; `lib.rs` is unchanged (`pub mod views;`).
- `crates/server/src/api/mod.rs`: one `pub mod refs;` and one `.merge(refs::routes())` in `session_routes`. Merge hot spot (each group adds its own line there).
- Generated TS (committed): `web/src/api/generated/{AttachmentView,CardRelations,NoSession,Parent,Parts,RelatedTicket,TicketRef,TicketRefsView,Totals}.ts`.
- No dependency added.
