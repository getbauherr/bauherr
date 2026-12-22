# views-board

Slice `port/views-board`: the SQL-backed views behind the board, inbox and factory page, and api.md rows 8, 9, 11, 12.

## What exists

Views in `crates/server/src/views/` (all take a Workspace; board-level ones take a `RowFilter`):

- `lanes`: `load_lanes`, `load_lane_after`, `load_lane_totals`, `LaneCursor`, `ByStage<T>`.
- `board`: `board`, `lane_more`, `lane_cursor`, `held_of`, `relation_counts`, `to_card`, `BoardCard`, `Board`, `BoardScope`.
- `inbox`: `load_inbox`, `inbox_more`, `Inbox`, `InboxChunk`, `InboxCursor`, `InboxSizes`.
- `stats` (`stage_stats`), `stays` (`load_medians`), `owner` (`waiting_on_owner`), `capacity` (`capacity_of`), `someday` (`someday_counts`), `memory_products`, `holds` (`holds`, `no_agent_connected`), `first_look`, `factory` (`load_factory`, `FactoryView`).

Handlers in `crates/server/src/api/board.rs`: `GET /api/board`, `GET /api/board/lanes/{stage}`, `GET /api/inbox`, `GET /api/inbox/more`; `pub fn routes() -> Router<AppState>`.

Tests: `views_board`, `views_board_inbox`, `views_board_stats`, `views_board_look`, `views_board_api`; two rows in `auth_matrix.rs`.

## Borrowed

Private or `pub(crate)` copies from modules that belong to other slices. Replace by the owning slice.

| Here | TypeScript | Owner |
|---|---|---|
| `views/classified.rs` `classified_in` (`loadCandidates`, `admittedToday`) | `intake/candidates.ts`, `views/classified.ts` | intake |
| `views/not_started.rs` `load_not_started` (`recentPulls`, `causeOf`, `causeText`) | `readiness/not-started.ts` | readiness |
| `views/first_look.rs` private `adoptable` (`loadAdoptions` SQL), filtered by Workspace | `intake/adopt.ts` | intake |

## Defects

- `question_drafted` is inverted in the inherited status rules (kept).
- `loadInbox`: the group total is 0 when the group size is 0 (kept).
- The inbox chunk always carries a cursor when it has cards; `/api/inbox/more` returns it only for a full page (as the clients filter by fullness).
- `first_look` reads `data.source.external` without a coalesce: a record without the key counts as not ready (kept).

## Dropped

- `views/classified.ts` forwarder, and the `heldItems` helper (covered by `held_of`).

## Reduce later

- `holds::no_agent_connected` has no caller outside `holds` (kept public for the factory page TypeScript parity).
- Cursor edge: a parked ticket is never part of a lane cursor; a lane page continues over unparked rows only.

## Deviations

- Borrowed functions take `&mut PgConnection` (several statements), single-statement views take `impl PgExecutor`.
- Intervals are exact hours in SQL (`ago_sql!`), not day arithmetic in the host.
- Cursors keep ISO strings and are parsed on use (ts-rs cannot export `serialize_with`); a bad one is 404.
- Nullable forge timestamps are `coalesce(forge_created_at, created_at)`.
- `waiting_on_owner` takes `now` as a parameter.
- The Someday link uses `forge_io::connect::web_origin`; its error is a 500 (the TypeScript threw).
- `/api/board` ignores bad query values (as the TypeScript); lane endpoints answer 404.
- Not built: api.md rows 51 (memory) and 81 (connect) need the memory-documents store and connect slices; the `sessions` view named for this slice in the base notes is not in the task list.

## Integrator

- `api/mod.rs`: `pub mod board;` and one `.merge(board::routes())` in `session_routes`.
- `views/mod.rs`: module lines for the new views.
- `tests/auth_matrix.rs`: `ROWS` grows to 8 (`/api/board`, `/api/inbox`); owned by the base slice.
- Generated TypeScript in `web/src/api/generated/` is committed.
- No dependency added.
