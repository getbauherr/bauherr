# Port notes: core-intake-requests

Slice: the pure rules of intake, refine and requests in `crates/core` (`intake/`, `refine/`, `requests/`, `text/markdown.rs`). No IO, no clock: `now`, the disclosure line and the link signer come in as arguments. `intake::questions_body` is the hook for `stages::Texts`.

## Defects

Ported as they are.

- `asFactoryIssue` makes the candidate trusted and not a bot, which also sets `external` to false.
- `partOf` (refine refs) decides a criterion by `startsWith('c')`, so any ref starting with `c` counts as one.
- The refine prompt says "at most 7 criteria / 7 plan steps" but `applyBriefPatch` does not enforce totals.
- `sendRequest` writes to the forge inside the database transaction; recovery relies on `reference`.
- The third-round branch of `acceptRound` is reachable only by a direct call: `checked` refuses a reply with questions once `rounds >= MAX_ROUNDS` before `acceptRound` runs.
- `displayRef` with a non-numeric `original` goes through `Number(original)` and yields NaN.

## Dropped

- The author branch of `issueCommentBody` and `ROLE_WORDS`: the only caller passes null.
- `mirrorRefined` (server wrapper, not pure), the `RequestModel` alias.
- `fileToken` and `pictureToken` duplicates: HMAC signing stays with the server; `body_of` takes a `link` closure.
- The duplicate `NewComment` and `IntakeFacts` types.
- `NO_REFINEMENT`: replaced by `RefinementView::default()`.

## Reduce later

- The `flow` entry of `REF_PATTERN` and `PARTS`.
- The intake eval (`modules/intake/eval`) is ported as `intake/eval.rs` (12 cases in `eval_cases.json`, `THRESHOLD`, `evaluate`, the fix-turn accounting); nothing in the TypeScript outside its test drives it.
- `held.ts`, a thin wrapper over `classify`.
- `similar_open` and the mirror search duplicate each other.
- `loadCandidates` and `loadAdoptions` are near-duplicates.
- The `joinExisting` record lookup.
- The role-word tables of requests.

## Deviations

- `parse_reply` reports the first issue as `path: message` after "The model's reply does not fit: ", not the zod JSON dump.
- `StoredEvent {id, created_at, event}` lives in `intake.rs`; `refine` and `requests` import it.
- `DISCLOSURE` is a parameter of `rounds_of` and `intake_facts` until `text::disclosure` exists.
- `insta` (dev, snapshots) was added to `crates/core/Cargo.toml`. The heading and label patterns of the facts are hand-scanned in `intake/lines.rs` (no lookahead, so no `fancy-regex`); checked against the regexes on 2 million random lines.
- `settle` of the eval is split into `settle_first` / `settle_after_fix` so the server can await the model between them; the result schema comes in as a `Check` closure.
- Pinned strings of the server halves that core words: `comments_title`, `NOT_THE_REQUESTS_CONVERSATION`, `CLOSED_TURN`, `system_of`.
- `request_context.json` rows hold `fields` in jsonb key order (shorter keys first), as the draft is read back from the database.
- The label regex `{2,40}` counts code points, JS counts UTF-16 units.
- Floats in the pin message print with Rust `Display`, not JS `Number` formatting (differs for exponents).
- `unseen_comments`, `comments_of`, `classify` take loaded data as arguments; no SQL.
- Tests replay vectors generated from the TypeScript (`tests/intake/vectors/*.json`).
