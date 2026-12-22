# Port notes: views-ticket

Slice: `crates/server/src/views/{ticket,ticket_parts,ticket_pull,ticket_relations,run,sessions,model_cost,instruction_files,messages,borrowed}.rs`, `crates/server/src/api/{tickets,files}.rs`, tests `crates/server/tests/views_{ticket,ticket_parts,ticket_relations,run,files}.rs`.
TypeScript: `core/views/{ticket,ticket-parts,ticket-relations,run,sessions,model-cost-view,instruction-files}.ts` and the loaders they call.

## What exists (public API)

| File | Items |
|---|---|
| `views/ticket.rs` | `ticket(conn, workspace, record_id, now) -> TicketView` (the `Ticket` of the page; a record of another Workspace is `RecordNotFound`), `TicketView`, `TicketSource`, `Timing`, `ScreenPair`, `views_waiting` |
| `views/ticket_parts.rs` | `RunView`, `load_runs`, `ProofView`/`ProofGroup`/`load_proofs`, `MirrorItem`/`load_item`, `CheckView`/`load_checks`, `OtherPull`/`load_other_pulls`, `closed_by_adopted_pull`, `pull_number_of` |
| `views/ticket_pull.rs` | `PullView`, `StagingView`, `DeployView`, `Pulls`, `pulls_of`, `deploy_of`, `staging_of`, `verify_since_of` |
| `views/ticket_relations.rs` | `TicketRelations`, `RelationGroups`, `RelatedItem`, `PartTicket`, `Candidate`, `item_of_record`, `record_of_item`, `load_ticket_relations`, `search_tickets` |
| `views/run.rs` | `run_page(conn, workspace, run_id, with_cost, now) -> RunPage` (`RunPart`, `RunTicket`, `RunPull`) |
| `views/sessions.rs` | `agent_sessions(db, workspace, owner, now) -> Vec<SessionRow>`, `SessionState`, `SessionTicket` |
| `views/model_cost.rs` | `model_cost(conn, workspace, product, days, now) -> ModelCostView` |
| `views/instruction_files.rs` | `instruction_files_of(conn, workspace, product) -> InstructionFilesView` |
| `views/messages.rs` | `messages_of(conn, conversation)`, `MessageView`, `StoredFileView`, `CommentFileView` |
| `api/tickets.rs` | `GET /api/tickets/{id}` -> `TicketPage {view, relations, feed, steer, builtShape, may}`; `GET /api/tickets/{id}/relations/candidates?query=`; `GET /api/runs/{id}` -> `RunTarget {recordId, stage}`; `id_of` |
| `api/files.rs` | `routes()` (session): `GET /api/conversations/{id}`, `/conversations/{id}/files/{file}`, `/attachments/{id}`; `token_routes()` (open): `/request-files/{id}/{file}/{token}`, `/request-pictures/{id}/{attachment}/{token}` |

`cost-view.ts` has no SQL loader (only pure functions, already in core); nothing to port. `/api/refs` stays in `api/refs.rs`.
views-pages may now build the request story on `ticket()`.

## Defects (ported as they are)

- `ticket.rs`: intake comment `forge_created_at` null reads as the epoch (JS `z.coerce.date(null)`); not fixed.
- `ticket_relations.rs`: a related item reads `Closed` by the mirror state, not by the record's ended state; a closed record behind an open issue still shows its stored stage.
- `borrowed.rs` `similar_items`: ranking is `f32` as in Postgres `ts_rank`; ties order by id, so ranks equal to the display precision can swap with another database version.
- `sessions.rs`: a session that never connected falls back to `created_at` for both timestamps (the TS read null as epoch-less); only the shape of the string differs.

## Dropped

Nothing dropped.

## Reduce later

- `RunView` and `RunRow` carry `context` parsing by hand because core's `StoredContext` has no `Deserialize`; give it one and delete `context_of`.
- `ticket.rs` clones events once for `failures_of`; build the `AppEvent` vector once.
- `borrowed.rs` `similar_items` splits words with `char::is_alphabetic`/`is_numeric` instead of `\p{L}\p{N}`; identical for the data seen.

## Borrowed

Private copies in `views/borrowed.rs`, listed with the TypeScript they come from. When the owning area is ported, delete the copy and import:

| Function | TypeScript |
|---|---|
| `similar_items`, `ItemHit`, `ItemKind`, `ItemState` | `core/mirror/search.ts`, `core/mirror/match.ts` |
| `load_intake_facts` | `core/intake/facts-store.ts` |
| `load_not_started`, `NotStarted`, `NotStartedCause` | `core/readiness/not-started.ts` (also needed by views-board `holds.ts`) |
| `product_of_record` | `core/readiness/tickets.ts` |
| `find_steer_conversation` | `core/steer/store.ts` |
| `find_request_conversation`, `comment_file_rows` | `core/requests/comments.ts` (also needed by views-pages `request-story.ts`) |
| `Part`, `parts_of` | `core/relations/parts.ts` |

## Deviations

- Statement parameters replace interpolated SQL fragments.
- Costs are `cost_micro_usd / 1e6`; `run_model_cost.day` is a date bound as `NaiveDate`.
- `ticket()` takes `now` from the clock, not `new Date()`.
- `RunView.role` and `status` are enums, not strings.
- `GET /api/runs/{id}` returns only `RunTarget` as api.md row says; `run_page` serves the run page for the later page slice.
- Candidates answer 404 for a record outside the Workspace and `[]` for a record without a mirror issue.
- `may` is computed with core `may_decide` for the current Workspace.

## Integrator notes

- Merge hot spots: `crates/server/src/api/mod.rs` (two `pub mod`, two `.merge`, one `files::token_routes()` in `open_routes`), `crates/server/src/views/mod.rs` (ten `pub mod`).
- Generated TypeScript under `web/src/api/generated/` is committed.
- Tests need `DATABASE_URL=postgres://bauherr:bauherr@127.0.0.1:54340/bauherr`.
