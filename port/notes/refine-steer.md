# Port notes: refine-steer

Slice: `crates/server/src/refine/` (`core/refine/{turn,mockup,mirror}.ts`, the db halves of `answer.ts`, `app/(app)/(shell)/tickets/refine-actions.ts`, `lib/mockup-setting.ts`) and `crates/server/src/steer/` (`core/steer/*.ts`, `app/(app)/(shell)/inbox/steer.ts`). Tests `crates/server/tests/{refine,refine_mockup,refine_actions,steer,steer_actions,steer_parts}.rs` and `tests/refine_support/`. `refine.rs` and `steer.rs` became directories.

## What exists (public API)

| Item | Use |
|---|---|
| `refine::refine_turn(pool, llm, &TurnInput) -> Result<RefineOutcome, StoreError>` | One model turn; `Refined { status, note }` or `Failed { reason }` (the failure is logged as `brief.refine-failed`) |
| `refine::{answer_decision, pin_comment, retry_source}` | The db halves of the three owner inputs; return the `RefineFrom` (`RefineError::Decision` carries the sentence) |
| `refine::{latest_html_mockup, add_mockup_version, writes_mockups}`, `HtmlMockup` | Mockup pages; `writes_mockups` reads the Connection setting |
| `refine::mirror_refined(pool, engine, record_id)` | Re-posts the status comment when the Brief came back (`fold().returned`) |
| `refine::{answer_brief_question, comment_on_mockup, retry_refinement}(state, engine, &Actor, &Value) -> error::Result<RefineResult>` | One per former server action. `raw` is the body with `recordId` merged in. Invalid input, missing ticket: `ApiError::NotFound`. Refusals: `RefineResult { error }`. Failed turn: `{ failed: true }`. A `rewrite` turn takes `engine.decide` request-changes |
| `steer::steer_turn(pool, llm, now, &SteerInput) -> error::Result<SteerOutcome>` | One steering turn; writes only the two chat messages |
| `steer::{steer_ticket, note_undone}(state, person, workspace, record_id, ...)` | The two actions; `steer_ticket` takes the text (trimmed, 1..10000) and answers `SteerResult { outcome }` |
| `steer::{find_steer_conversation, steer_conversation}` | The title-based lookup the views borrowed |
| `steer::{parse_reply, intent_of, context_of, system_of, turns_of}`, `SteerOutcome`, `DecideIntent`, `Intent` | Pure parts, exposed for tests and the page |

`RefineResult`, `SteerResult`, `SteerOutcome`, `DecideIntent` derive ts-rs and export to `web/src/api/generated/`.

## Defects

Ported as they are.

- `core/steer/store.ts` `steerConversation`: find then create without a lock; two first messages at once can start two steering conversations (the lookup then takes the lowest id).
- `core/steer/store.ts`: the conversation is found by its title `Ticket <id> steering`; a conversation of the same title on the same record is taken over.
- `core/refine/turn.ts`: the prompt says "at most 7 criteria / 7 plan steps", nothing enforces it (see core-intake-requests).
- `core/refine/turn.ts` `prepare`: the record and the mockup are read before the model call without a lock; only `persist` guards with the version, so a concurrent change fails the turn (`Record N changed while the factory thought: try again.`) instead of being merged.
- `lib/mockup-setting.ts`: a Workspace without a model Connection counts as "writes mockups" (`undefined !== '0'`).
- `core/steer/intent.ts`: `own-answer` is offered as an option on an agent question and needs words, so the chat can propose it; nothing says what the words answer.

## Dropped

- `core/refine/mirror.ts` as a file: `mirror_refined` lives with the actions (spec: high).
- The fake models of `app/(app)/lib/fake-{refine,steer}-model.ts` (e2e only): they belong with `seed`/the e2e wiring.
- `RetroModel` closures: `state::Llm` with `Tier::Standard` (the gateway model of the TypeScript was the `standard` tier too).

## Reduce later

- `turn::core_events` repeats the `StoredEvent` conversion `views/ticket.rs` does inline.
- `prepare` reads the events once more than the view does; it could take them from the caller.
- `steer::context_of` is public only for its snapshot test.

## Deviations from the TypeScript

- `refine_turn` takes `(pool, &dyn Llm, &TurnInput)` and returns `StoreError` for what TypeScript rethrew. The three refusals of `persist` (`PatchRefused`, `InvalidPatch`, `VersionConflict`) come out of the lock as `RecordError::InvalidPatch` / `VersionConflict` (a `PatchRefused` is mapped to `InvalidPatch` with its own sentence) and are logged as a failed turn after the transaction rolled back; the sentences are unchanged.
- The model is asked with `Tier::Standard`; errors are `LlmError` (`ModelNotConnected` sets `unreachable`). Its text is the reason, as `Error.message` was.
- Mockup versions store `bytea`; `token_hash` is 32 random bytes hex, `lease_hash` `'refine'`, `expires_at` now, as the filler of the TypeScript. A page that is not UTF-8 reads lossy, as `Buffer.toString('utf8')`.
- `answer_decision` takes the record lock (`db::with_record_lock`) and writes `decisions` with `with_answers` (the TypeScript `storeAnswers`).
- `RefineError` joins the decision refusals, the store, the engine and the database; the action layer turns a missing record into 404 and any other non-refusal into a 500.
- Steering actions take typed arguments (`record_id`, `text`) where the TypeScript parsed `unknown`; refine actions keep `raw: &Value` because the core parsers read the body.
- `SteerResult.error` exists for the shape of api.md 1.3; nothing sets it.
- `Intent::Refused` is not a variant of `SteerOutcome`: like the TypeScript it is stored in the chat and answers `SteerOutcome::Answer`.

## How it is tested

Real engine and stage modules (`engine_support::Rig`), the scripted model, a fixed clock. `refine` 16 tests (turn, settle, failure and retry, unreachable, own question, refused patch, version guard, answer refusals, approve after refine, status comment mirror with and without a returned Brief), `refine_mockup` 5 (pin numbering, new version, setting off, stale version, Connection choice), `refine_actions` 5 (results, 404s, refusal sentence, rewrite sends the Brief back, pin message), `steer` 12 (intents, injection, plain answers, refusals, comment, model failure, history, prompt size, approve with recommendations, needs-note, a snapshot of the facts JSON), `steer_actions` 3, `steer_parts` 3 (reply parsing, limits, turn merging). Every query of the slice runs in at least one `#[sqlx::test]`.

## Needs outside the slice

- `views/borrowed.rs`: delete `find_steer_conversation` and import `crate::steer::find_steer_conversation` in `views/ticket.rs` (same signature).
- `api/tickets.rs` (next round): rows 19, 20, 21 call `refine::{answer_brief_question, comment_on_mockup, retry_refinement}` with `Actor { person, workspace }` and the body with `recordId` set from the path; rows 25, 26 call `steer::{steer_ticket, note_undone}`. `Person` is built from `Access` as `engine` callers do (role, `workspace_ids`).
- Callers hold no pool connection while they wait for these functions (they call the engine).
