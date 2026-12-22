# Port notes: core-retro-releases

Slice: the pure rules of `retro`, `insights` and `releases` in `crates/core` (specs: `port/spec/retro-insights-releases.md`).
No IO, no clock, no database. Time and ids come in as arguments.

## Defects

Ported as they are.

- `build_outcome`: a change the owner already has in the outcome replaces the whole fresh change of a later proposal revision with the same id (title, section, remove and add too), not only its decision and edited text (spec 9.4).
- `limit_notes`: tickets of the other kind are put on the cut list while an entry is read, also when that entry is then dropped for an empty sentence. They still get their own plain item if no other entry covers them.
- `clean` is not word-aware: `a/b/c#1` becomes `a/` (the reference `b/c#1` is cut out of the middle) and `version#2/3` becomes `version /3`.
- `edit_item` marks an item edited even when the new text equals the old one.
- Two semver orders exist: `insights::range::compare_versions` (pre-releases compared identifier by identifier, build metadata refused) and the order of `readiness/release-facts.ts` (`localeCompare` of the pre-release part, build metadata accepted). Only releases without pre-release part are sorted by the second, so `releases::version` sorts by the three numbers. Suggested fix: one semver module.
- `apply_retro` of an applied Retro returns before any permission check (`ready_to_apply` keeps that order, spec 9.2). Suggested fix: check the person first.
- `with_agreed` reports a change when the stored list had a duplicate, as the TypeScript does with `new Set`.

## Dropped

Nothing of this slice is dead with high confidence.

## Reduce later

- `findings` (`Axis`, `TicketFacts.findings`, the three `findings*` figures): not shown in the opening, only judged for far-off. Spec 7, medium.
- `RangeInput::Since` and `RangeInput::LastRelease`: no producer outside tests (spec 9.20). Medium.
- `retro::history::NOTE_KINDS`, `INSTRUCTION_FILES`, `FILE_LIMIT`, `NOTE_LIMIT`: constants for the server's SQL and forge calls; no core consumer.
- `insights::figures::median` repeats `median` of `views/insights.ts`; one of the two goes once `views.rs` lands.
- `releases::version::{is_version, is_release}` repeat the semver helpers of `readiness/release-facts.ts`; take the readiness ones once `readiness.rs` lands.
- `Figures` is an array indexed by `FIGURE_KEYS`; a struct with twelve fields would read better if more than `get` is needed.

## Deviations from the TypeScript

- Ids of new note items come from a `NewId` closure (`&mut dyn FnMut() -> String`), the server passes `Uuid::new_v4`. No `uuid` dependency in core.
- `resolve_range` is two steps because core cannot call the forge: `RangeInput::tag(&tags)` names the tag whose release date is needed (`tags` is read only for `LastRelease`), then `resolve_range(input, now, Some(&TagDate))` finishes. The error sentences are the same.
- `notes_from(classified, answer, new_id)` is `generate` without the model call: the caller skips the model when `listed` is empty, passes `None` when the model failed.
- `forge_text` takes the `inertBlock` filter as an argument (`text/markdown.rs` belongs to the requests slice).
- `build_outcome` takes the three document texts (`bases`, in the order of `DOCUMENT_SCOPES`), the known proposals and the earlier outcome instead of reading them; `check_person`, `ensure_decided`, `ready_to_apply`, `kept_documents` and `issue_of` are the pure rules of `applyRetro` in its order.
- `build_opening(report, titles, runs, earlier)` is the pure part of `buildOpening`; `earlier` holds the openings of the product's earlier Retros newest first.
- `insights::report::range_report` takes the tickets of the three earlier ranges (`earlier_ranges` names them; the first is also the range figures compare with) instead of loading them.
- `ChatTurn` lives in `retro::prompt`; the `RetroModel` seam and `ModelUnavailable` stay with the server's `state.rs`.
- Cost is `f64` USD in `TicketFacts.cost_usd`: the server converts the micro-USD integers of `stage_runs`.
- `retro::schema` reads with the zod rules (trimmed non-empty texts, `null` refused for optional members, whole numbers also as `3.0`). Serde also reads a JSON array as a struct, so a reply that holds an array where an object belongs is read where zod refuses it; only the top level is guarded.
- `NoteItem.title` is optional on reading (zod requires the key); the TypeScript always writes it.
- Dates are `DateTime<Utc>`, not `Date`; ranges are compared at nanosecond precision, the stored columns keep milliseconds.
- `MemoryStage::section()` replaces `STAGE_LABEL`; `MemoryError`, `MemoryNotFound`, `MemoryInvalid` belong to the memory documents of the server, only `NotAllowedToChangeMemory` is a `RetroError` variant.
- `coerced` (`z.coerce.number()` of ticket numbers): a whole number is kept, other numbers match no ticket and are dropped; strings, booleans and `null` coerce as in JavaScript, arrays and objects refuse the entry.

## Needs outside the slice

- `text/markdown.rs`: `inert_block`, to pass to `forge_text`.
- `readiness.rs`: `is_version`, `is_release`, `sort_versions` (see Reduce later).
- `views.rs`: `median` (see Reduce later).
- The server's `releases.rs`: `partition`, `MergedTicket`, `checksOf` and the other pure parts of `state.ts`, `view.ts` and `run.ts` that this slice did not take (`DEPLOY_LIMIT_MINUTES`, `LEASE_MINUTES`, `MAX_VERSIONS`, `NOTES_MAX`, `PASSED`).

## How the tests were made

`crates/core/tests/retro_insights_releases/vectors/*.json` are recordings of the TypeScript (`bun vectors/generate.ts`, needs zod 4.6.7 and stubs for `@payloadcms/db-postgres` and `yaml` on the module path): text cleaning, areas, version rules, apply of a change, sections, reply reading, the opening turn, notes (classify, plain, prompt, limits of answers), forge text, merge and run questions. The other tests port the pure cases of `retro-changes`, `insights-figures`, `insights-outliers`, `insights-range`, `release-version`, `release-notes`, `release-notes-store` and the pure parts of `retro-flow` and `release-since`.

## Review round

- Server memory slice needs `MemoryError` (NotFound, Invalid, NotAllowed) from `core/memory.ts`; core only has `RetroError::NotAllowedToChangeMemory`.
- `build_outcome` now takes the `RetroState` and refuses an applied Retro.
