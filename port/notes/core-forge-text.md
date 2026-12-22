# Port notes: core-forge-text

Slice: pure rules in `crates/core`: `text/{status,pull,review,disclosure}.rs`, `relations/`, `readiness/`.
Tests: `crates/core/tests/rules/`; the TypeScript's answers are in `vectors/*.json`, written by
`vectors/generate.ts` (`bun crates/core/tests/rules/vectors/generate.ts` after `bun install` and building `packages/adapters`).

## Defects

Ported as they are.

- `parsePathSets` (`lib/path-sets.ts`): `name in out` runs on a plain object, so the set name `constructor` is refused as "listed twice". Fix: `Object.hasOwn(out, name)`.
- `checksNotStarted` (`readiness/checks.ts`): "waited up to X" reads the first entry of `waiting`, not the longest wait; right only if the loader sorts by wait, descending. Fix: take the maximum.
- `planStageLabels` calls `assertNamespaced` on labels that are namespaced by construction; the check cannot fail. Ported as `assert_namespaced` (pinned by `forge-labels.test.ts`) but `plan_stage_labels` no longer calls it.

## Dropped

- `APPROVED_PLAN`, `closeReasonLabel`, `stageOf` of `packages/adapters/src/stage.ts`: adapters spec 295 marks them dead with high confidence (no caller outside the adapters); the forge slices keep what they need. `setStage` is IO and belongs to the forge crate.
- `conflict-note.ts`: already in the kernel as `fold::conflict_note`; `text::status` re-exports it.
- The SQL halves of `relations/{blockers,parts,proposal}.ts` and `readiness/{load,view,...}.ts` belong to the server modules; only their pure decisions are here (`blocker_of`, `state_of`, `part_finished`, `parts_unfinished`, `refused_relations`).
- `readiness/release-facts.ts` `workflowOf` and the other YAML reading: needs a YAML parser and the forge reader, so it belongs with the server `readiness` module (`serde_yaml_ng` is in the workspace). Only the semver helpers and `version_input_of` are pure and are here.
- `readiness/suggest.ts` `suggestRiskAreas`: server module; `RiskSuggestion` is defined here.

## Reduce later

- `text::disclosure::assert_namespaced`, `LabelOutsideNamespace`, `NAMESPACE`: no caller after the dropped call above.
- `readiness::releases_only`, `is_version`: used only by the release module and the readiness check respectively; keep if the releases slice does not need them.
- `readiness::describe_change`: no non-test caller found in the TypeScript.
- `relations::normalised`: used by the relation writer only; `Presence` could be a bool.

## Deviations

- `pull_title` cuts at 120 UTF-16 units like `slice(0, 120)` but never inside a surrogate pair (JavaScript can leave a lone surrogate, which Rust strings cannot hold). The vectors drop that trailing lone surrogate from the TypeScript answer.
- Pre-release order (`localeCompare(b, 'en', { numeric: true })`) is emulated for ASCII: `-` before `.` before digit runs (by value) before letters (case-insensitive, lower case first on a tie). Non-ASCII characters sort after ASCII by code point; ICU may differ. Numeric parts of a version compare as digit strings, so they stay exact beyond 2^53.
- `format_path_sets` sorts by byte order (`BTreeMap`); `localeCompare` gives the same order for names that `parse_path_sets` accepts (`[a-z][a-z0-9-]*`).
- `held_up` takes `Stay { stage, ci, queued }` per Ticket; the views slice's `TicketTime` maps onto it. `NOT_STARTED_AFTER_MS` and `HELD_UP_DAYS` live in `readiness`.
- `refused_relations` takes the number-to-item lookup as a closure and the stored edges as a slice; the server loads both.
