# Slice mirror: notes

Code: `crates/server/src/mirror/`. TypeScript: `core/mirror/*.ts`, `core/hooks/*.ts`, the `mirror-item` task of `core/jobs.ts`.

| Module | TypeScript | Holds |
|---|---|---|
| `sync` | `sync.ts`, `item.ts` | `sync_sources`, `refresh_item`, the `Sync` dependencies |
| `pulls` | `pulls.ts` | pull requests, checks, mergeability, deploy checks, reconcile |
| `store`, `sources` | `store.ts`, `merge-store.ts`, `source-store.ts` | SQL on `mirror_*` and `ticket_sources` |
| `map` | `map.ts` | forge types to rows, batch and time helpers |
| `facts` | `facts.ts`, `instruction-files.ts` | repository facts, instruction files |
| `search` | `search.ts`, `match.ts` | `search_items`, `similar_items`, `query_words` |
| `react`, `react_store`, `react_run` | same names | pure reactions, their input, the run under the record lock |
| `hooks` | `core/hooks/*` | `receive`, `run_item_job`, reducers, signatures |

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `react_run::react_locked` | Returns early for every closed Ticket except an archived one. A Ticket closed on the forge is never restored when its issue is opened again, although `react::issue_reopened` handles it and `open_records` lists it | Let `Closed::ClosedOnForge` pass the guard |
| `pulls::reconcile` | Any forge error while reading an item again marks it gone: a rate limit or an outage too | Mark gone only on `ForgeError::NotFound`, pass the rest on |
| `react_store::records_of_items` | A changed pull request makes every Ticket of the repository in Verify or Ship react, not only its own; the join does not compare `source_forge` | Join on `r.pr = i.number` for all Tickets |
| `react::reporter_replied` | Compares the forge time of a comment with the server time of the `forge.write.done` event; clock skew can miss a reply or count an older comment | Compare with the forge time of the question comment in `mirror_comments` |
| `store::upsert_item` | The row is unique per `(workspace, repo, number)` and `source_id`, `product_id` are overwritten: two sources of one repository in a Workspace share and fight over the rows | One ticket source per repository and Workspace in the schema |

## Dropped

High confidence dead; not ported.

| Item | Why |
|---|---|
| `deleteSourceMirror`, `deleteProductMirror` | Foreign keys cascade (test `deleting_a_source_removes_its_mirror_and_no_row_of_another`) |
| `mirror/collections.ts` | Payload collection configs; the schema is the migration |
| `row-values.ts`, the zod row schemas | sqlx binds and `FromRow` |
| `match.ts` fragment builders (`anyWord`, `contentWords`, `sharedWords`, `sharesEnough`) | Only `search.ts` used them; the SQL is one static statement now |
| `HOOK_QUEUE` (`poll`) | `jobs` has no queues |
| `withTickets`, the `reader.tickets(repo)` half of the reader | `ForgeRead` is one trait since the forge-read slice |

## Reduce later

| Item | Why |
|---|---|
| `Neighbours`, `Engine` | Seams for slices that did not exist yet. Once relations, readiness, intake and the engine are in the tree, direct calls may do; keep a trait only where a test needs the fake |
| `mirror_items.merge_check` (`"<head>@<base>"`) with `conflict_sha` | An encoding of "mergeability known for this head and base"; two nullable columns say it plainly |
| `mirror_items` columns `assignees`, `author_trusted`, `author_is_bot`, `closes`, `url` | Written here, read by other slices only; check the readers before dropping |
| `ItemHit.rank` | Read as `real` and widened through its shortest decimal text to match the JSON the TypeScript returned |
| `hooks::store::Webhook.kind` | A `String`; `ForgeKind` once the Connection row has a typed kind |
| `map::lookback_from` | One subtraction |

## Deviations

- The poll cursor is an instant in Rust. It is stored as `api::iso` text like before; a stored cursor that does not parse reads as none (the TypeScript passed the string on).
- `Neighbours` (relations sync, risk suggestions, after-sync hook) and `Engine` (config, advance, status effect) are traits; errors cross them as `BoxError` inside `MirrorError::Outside`. `MirrorError::forge()` finds a `ForgeError` behind either, also when `after_stored` passes on the `MirrorError` of `react_to_items`, so a forge error raised by a neighbour still holds the Connection like `holdForError(error)` did.
- `reconcile` marks an item gone on a forge error only; a database error fails the source (the TypeScript `catch` swallowed both).
- `save_budget` runs only when the forge client of the Connection could be built: the budget is read from that client, not from a process-wide map.
- A Connection without a forge client stores the text of the `ApiError` as the source error. "no reader for `<repo>`" was a sentence of the test harness.
- The sync and `refresh_item` take the pool and a connection per database step, as the TypeScript did per statement; none is held during a forge call (`tests/mirror_pool.rs`, on a pool of one connection). `Neighbours::sync_relations` and `save_risk_suggestions` get a connection for their own call only and must not read the forge on it. `facts::refresh_facts` and the functions of `pulls` take `&PgPool`.
- `query_words` splits at `!char::is_alphanumeric` (std) instead of matching `[\p{L}\p{N}]+`: a spacing vowel sign (Devanagari and the like) or an enclosed letter stays inside a word where the TypeScript split there. Combining accents split in both.
- `ItemContext.touched` is a `Vec` in first-touch order, not a `Set`.
- `error_text` and `cut_agents_file` cut at UTF-16 units but never between the halves of a surrogate pair.
- `react_to_*` take `now` and the `Engine`; `Engine::write_status` stands for `runEffects(deps, id, [{ kind: 'status' }])`.
- `checks_state` returns `state::Checks` (never `None`) instead of a string.
- `hooks::receive` returns the `StatusCode` (202 or 401); a stored secret that does not decrypt is an error, as the TypeScript threw. The secret lives in `config::Secret`.
- Hook numbers must be JSON integers: `4.0` is refused where zod's `int()` took it. GitHub and GitLab send integers.
- `mirror-item` jobs go through `jobs::enqueue` with the supersede key `mirror-item:<source>:<kind>:<number>` and the payload `{source, kind, number}`; a payload of another shape fails the job with the serde error.
- `GitLab Deployment Hook`: `commit_url` is checked without a regex (last path segment 7 to 64 lower-case hex digits after `/commit`).

### Tests

- One `FakeForge` per test and the repository of `World::seed`, where the TypeScript used one fake per repository.
- A failing source is a `ForgeError::Rejected` (422): the plain `Error('forge says 502')` of the TypeScript has no twin, and a `Transient` holds the Connection of both sources.
- The mappers `item_from_issue`, `item_from_pull`, `comment_row`, `check_row` have no test of their own (they copy fields); the database tests read the stored rows.
- Fixed signature vectors: `openssl dgst -sha256 -hmac`, and the example of the GitHub documentation.
- Not ported, they need the engine or another slice: the stage changes of `mirror-conflicts.test.ts` (Ticket back in Build, builder queued, verify rounds), the observing Product of `mirror-react.test.ts` (no forge write), `checks-live.test.ts` (changes route, ticket view, schedule), the view half of `instruction-files.test.ts`, the 413 of `hooks-route.test.ts`.

## Needs from other slices

- Relations: `Neighbours::sync_relations` = `core/relations/sync.ts#syncRelations` for one synced issue, on the given connection.
- Readiness: `Neighbours::save_risk_suggestions(source, paths)` = `suggestRiskAreas` + `saveSuggestions` (`instance_state` key `risk-suggestions:<source>`); `paths` is `None` when the file list could not be read.
- Intake and engine: `Neighbours::after_stored(source, items)` = `afterSync`: `enterIssues`, then `mirror::react_to_items(pool, engine, now, items)`.
- Engine: `mirror::Engine` with `config_for` (`configFor`), `advance`, `write_status` (the effect `status`). Then port the stage assertions of `mirror-conflicts.test.ts` and `mirror-react.test.ts` (`run.started` after `checks.finished`, `waiting_on = nobody` after a close on the forge, and "writes nothing to the forge for an observing Product": one `reporter.replied`, no `forge.write.started`, still one comment on the forge).
- API: `POST /api/hooks/{connection}` among the open routes: body over `hooks::MAX_BODY_BYTES` answers 413, an id that is not a positive integer 401, else the status of `hooks::receive(pool, keys, id, headers, body, now)`, empty body.
- Worker: schedule `sync-mirror` (every minute, one at a time) calls `sync_sources`; job kind `hooks::MIRROR_ITEM` calls `hooks::run_item_job(sync, payload)` (no retry); the intake sweep calls `react_to_open_records`.
- Gate facts, run context, ticket view, MCP search, forge writer and readiness refresh import `react::checks_state`, `facts::{AGENTS_FILE_MAX, AgentsFile, BranchProtection, refresh_facts}`, `search::{search_items, similar_items}`, `map::*`, `store::{upsert_item, upsert_comments}`, `sources::{SourceRow, live_sources, live_source}`.
