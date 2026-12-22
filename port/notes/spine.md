# spine notes

Slice, step 1 of 2: `crates/server/src/forge_io/writer/` (`core/forge/{writer,write-session,write-store,relation-writes,release-writes,branch-update,merge-pending,merge-refusal,stack}.ts`), `crates/server/src/relations/` (`core/relations/{store,relate,sync,forge-link,keep,blockers,parts,proposal}.ts`), the `Merge` behind `state::Merge`.

## Defects

- `core/forge/write-session.ts`: a write is event, forge call, event, Mirror write, each its own statement. A crash after the forge call leaves `forge.write.started` without an end and the Mirror stale until the next sync. Ported. Suggested fix: reconcile started-without-end on start.
- `core/forge/merge-pending.ts`, `core/relations/forge-link.ts`: the read-again after a 5xx is tied to `GithubError`; a GitLab 5xx on a merge or a link is passed on unread. Ported (`connections.kind`). Suggested fix: decide per forge error class, not per forge.
- GitLab's own "still merging" answer (`ForgeError::MergePending`) was a plain error in TypeScript, so the Ship run failed where a GitHub pending merge waits. Ported: `Merge` answers it as `MergeError::NotReady`. Suggested fix: answer `Forge(MergePending)` and let it wait.
- `core/relations/keep.ts`: an error that is no refusal (forge 4xx, database) is swallowed; the kept relation is silently not written. The writer's own `forge.write.failed` is the only trace. Ported. Suggested fix: return the error for anything that is not a refusal.
- `core/relations/proposal.ts`: a proposed ticket that is not mirrored passes the check, and so does everything when the record's own issue is not mirrored; `keep.ts` refuses it only after approval. Ported.
- `core/relations/store.ts` `deleteEdge`, `edgesOfItem`: scoped by item id only, not by Workspace (ids are global). Ported.
- `core/relations/rules.ts` sentence "#1 cannot blocks itself." Ported with the core.
- `core/forge/write-store.ts` `findIssueByReference`: matches the reference at the end of the body by `LIKE`; a body that was edited after the reference is not found and a second issue is filed. Ported.

## Dropped

- `openBlockers`, `isBlocked` (`relations/store.ts`): no caller outside tests (spec: high).
- The `types` parameter of the relation functions and the "relation type added to the list (c6)" tests: the set is closed (three keys, database CHECK).
- `relations/forge-ops.ts`: one caller, inlined into `forge_link.rs` (spec: high).
- The `error.name` fallback for an empty message in `keep.ts`: every refusal carries a sentence.
- The zod row schemas of `write-store.ts`: `FromRow` structs.

## Reduce later

- `ForgeWriter::open_issues` with `SeriesIssue`/`SeriesRelation` and `link_series`: one caller (retro series) in TypeScript.
- `relations::relate::{add_relation, remove_relation}` (store only, no forge): tests only once the API uses the writer's.
- `draft_release`, `publish_release`, `start_deploy`: pass-throughs plus the observing check.
- `post_question` is `comment_on_issue` with events; `comment_on_ticket` differs by its marker only.
- `WriteError::Connect(ApiError)`: only because `Forges::forge` answers `ApiError`.

## Deviations from the TypeScript

- Limits live in the writer. A held Connection is refused before any event (`WriteError::Held`), and a rate-limit or outage answer sets the hold on the row's own Connection (`session.rs` `connect`, `noted`). TypeScript did both in `effects.ts`/the engine through `connectionOfRecord`. Order of refusals: target, observing, kind, hold.
- Mirror writes that belong to the mirror module go through `MirrorStore` (`upsert_issue`, `upsert_pull`, `upsert_comment`); the writer's own column updates (labels, state, head, status comment) are in `writer/store.rs`.
- `ForgeWriter` has private fields; `writer_for(pool, forges, clock, mirror)` is the only door and is `pub` because the wiring and the tests sit outside `forge_io`. Sessions are opened inside, per record (`Target`) or per Product (`ProductTarget`); nothing else calls `Forges::forge` for a write.
- `impl Merge for ForgeWriter`. `MergeError` has two variants, so: pending merge and a held Connection are `Forge(MergePending)`; a moved head is `Forge(MergeRefused { reason: "head moved" })`; any other forge answer is `Forge(e)` unchanged; unmirrored pull request, observing Product, wrong kind are `NotReady(sentence)`.
- `is_fixable_refusal` takes `&MergeError`; the regex is a substring list plus a word-bounded "behind", read on the message and on `MergeRefused.reason`.
- `sync_forge_link` and `settle_merge` take the `ForgeKind` instead of testing the error class.
- `relations::proposal::refused_relations` is the SQL half of `proposal.ts`; it lives here because the rule half is in the core.
- `relations/sync.ts` does not call the engine: no advance step is taken.

## How it is tested

Fake forge (`fail`, `calls`), fixed clock, `TestMirror` in `tests/writer_support`. `writer*.rs` 33 tests, `relations*.rs` 14 tests; every query of the slice runs in at least one `#[sqlx::test]`.
