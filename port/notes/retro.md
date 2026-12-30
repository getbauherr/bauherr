# Port notes: retro

Slice: `crates/server/src/retro/` (`core/retro/{apply,converse,history,opening,store}.ts`, the retro and memory actions and pages
under `app/(app)/(shell)/memory`, `lib/retro-{wiring,range,start}.ts`). The pure rules are `bauherr_core::retro`; the Memory
document versions are `store::memory`; the figures are `crate::insights`.

## Public API

Every function takes what it uses: `&AppState` (pool, `llm`, `forges`, `clock`, `config`), `&PgPool` where it only reads
and writes the database, `&ForgeWriter` for the one that opens tickets, and `&Who { person, workspace }`.
Operations return `retro::Result<T>` (`retro::Error`); the `actions` wrappers turn that into the answer the API sends.

| Module | Functions |
|---|---|
| `converse` | `start_retro(state, who, &StartInput) -> id`, `prepare_opening`, `send_message`, `accept_proposal` |
| `outcome` | `build_outcome(pool, who, id)`, `decide_change`, `edit_change`, `decide_ticket`, `target_of` |
| `apply` | `apply_retro(state, writer, who, id) -> Outcome` |
| `store` | `Retro`, `create_retro`, `load_retro`, `retros_of_product`, `unopened_retro`, `messages_of`, `add_message`, `add_first_message`, `save_agreed`, `save_outcome` |
| `views` | `retro_start_view -> Option<RetroStartView>`, `retro_view -> RetroView` (carries `opening`), `retro_outcome_view -> RetroOutcomeView` |
| `memory` | `memory_view -> MemoryView`, `save_document_action(state, who, &SaveDocumentRequest) -> ActionResult` |
| `actions` | `ActionResult`, `OutcomeResult`, `StartRetroResult`, the request structs, `action(Result<()>)`, `outcome_result(Result<Outcome>)`, `start_retro_action(state, who, &StartRetroRequest)` |
| `range` | `range_from_params` (the start form's rule), `range_of` (tag and last release from the forge), `short_date` |
| `opening`, `history` | `build_opening`, `range_preview`, `ticket_titles`, `run_count`, `ticket_notes`, `instruction_files` |
| `error` | `Error`, `MemoryError { NotFound, Invalid, NotAllowed }`, `Error::into_action`, `From<Error> for ApiError` |

The api mapping of a row of api.md 2.7: a write is `Ok(Json(action(op(..).await)?))` (`outcome_result` for rows 61 to 64);
`into_action` answers the sentence of a refusal, `NotFound` for a missing Retro and an internal error for the rest, as `failure()`
of `retro-wiring.ts`. A read returns `Result<_, retro::Error>`; `ApiError::from` maps it (404, 400, 502, 500).

## Defects

Ported as they are.

- `startRetro` (`converse.ts`): the Product is not checked against the Workspace for a date range; a foreign Product id makes a Retro with empty figures. Fix: look the Product up in the Workspace first.
- `rangeOf`: a tag without a release (or a backwards range) is a plain error, a 500 in the action. Rust: `Error::Range` is `Internal`. Fix: answer a `RetroInvalid` sentence.
- `day` of `retro-range.ts`: a date is read like the JavaScript `Date` of Bun reads it, so `2026-02-30` is 2 March and `2026-04-31` is 1 May (day 0 and above 31 are refused). Fix: refuse a day the month does not have.
- `tagsOf` of `retro-start.ts`: the release pattern has no end anchor, so `v1.2.3foo` counts; the sort then throws on it and the whole list is empty (two tags or more). Fix: anchor the pattern.
- `prepareOpening`: two concurrent calls both ask the model; only the first answer is stored. Fix: take the lock before asking.
- `sendMessage`, `acceptProposal`, `prepareOpening` do not look at the state: they work on an applied Retro too (spec 3.1).
- `instructionFiles` swallows every error without a log (spec, low).
- `ticket_titles` of `history.ts`: the ids the model cited as evidence are read without the Workspace, so a foreign ticket's title can show on the conversation page. Fix: `AND r.workspace_id = $2`.
- `sendMessage` unions the reply's agreed ids into the `agreed` loaded before the model call: a proposal accepted meanwhile is lost. Fix: union in SQL.
- `applyRetro`: two concurrent calls both pass the `saved` check and write the kept changes into the Memory document twice (tickets are guarded by the forge reference). Fix: lock the retro row or re-read `saved` before each document.
- `apply_retro` of an applied Retro answers before the permission check (core notes).

## Dropped

- `ConverseDeps`, `ApplyDeps`, `RetroModel`, `retro-wiring.ts` (`held`, `converseDeps`, `applyDeps`): the model is `state.llm` at `Tier::Standard` (the TypeScript asked the `standard` model of the Workspace), the skill is read from `config.pack_dir`, the factory repository is `config.factory_repo`, the writer is a parameter.
- `retro-model.ts` `gatewayModel` and `fake-retro-model.ts`: the gateway is `GatewayLlm`; the scripted twin of the fake model is in `tests/retro_support`.
- Nothing of this slice is dead with high confidence.

## Reduce later

- `store::memory::{DocumentScope, MemoryError}` and `bauherr_core::retro::memory::DocumentScope` are two enums for one thing; `retro::MemoryError` is a third spelling of the error (names asked for by the core notes).
- `ActionResult` is declared here (not exported to TypeScript); the API layer should have one for all areas.
- `RetroRow` repeats `store::Retro` with strings for dates; the SPA type is `Retro`.
- `opening::range_preview` and `build_opening` both load the tickets and their run counts; the start page could reuse the preview.

## Deviations from the TypeScript

- `edit_change` with an empty text is refused after the permission check and the load, the TypeScript refused it first.
- `retro_start_view` answers `Option`; `None` is the JSON `null` of `RetroStartView`.
- The start action returns `StartRetroResult { id | error }` (api.md 2.7); a form that names no usable Product or range answers neither field.
- `rangeFromParams` and the label of a range (`Since v1.2.0`, `5 Nov to 19 Nov`, `Since the last Retro`, `Last 30 days (no earlier Retro)`) are ported into `retro::range`: the server reads the form's text now. `short_date` writes `Sept` for September, as `toLocaleDateString('en-GB')` of Bun does.
- `retro_outcome_view` and `RetroOutcomeView.day` use the server clock.
- `ticket_titles`, `run_count`, `ticket_notes` take id slices and run `= ANY($1)`; `ticket_titles` is not scoped to a Workspace (as the TypeScript), the record ids come from the Retro's own opening or proposals.
- `memory_view.current` and the scope pick are ported from `memory-scope.ts`; the document's `repo_files` and the authors' e-mail addresses are read in the same call.
- The record lock does not exist for the Retro: a stored outcome is read, changed and written back as before.

## Needs outside the slice

- `api/mod.rs`: `pub mod retro; pub mod memory;` and `.merge(retro::routes()).merge(memory::routes())` in `session_routes` (rows 51 to 64 of api.md; the handlers call the functions above; the Bauherr extractor builds `Who` from the account and the current Workspace).
- `seed.rs` (feature `fake-forge`): the end-to-end fake model of `BAUHERR_E2E_FAKE_FORGE` is `FakeRetroModel` in `crates/server/tests/retro_support/mod.rs`; copy it into `src` and set it as `AppState.llm` when the flag is on.
- `web/src/api/types`: `RetroView`, `RetroStartView`, `RetroOutcomeView`, `MemoryView` and the request and result types are exported to `web/src/api/generated` by `cargo test`; they import `Opening`, `Outcome`, `Proposal` and `RetroState` from `../types/shared`.

## How the tests were made

`retro_flow` (9), `retro_tickets` (3), `retro_conversation` (8), `retro_outcome` (7), `retro_pages` (8), `retro_memory` (4) and `retro_range` (4): 43 tests on a Workspace with a Product on `acme/app` and one on the factory repository, six accepted tickets (one outlier with six verify rounds), the fake forge, the scripted model for the exact turns and `FakeRetroModel` (the TypeScript `fake-retro-model`) for the flows. The TypeScript cases of `retro-flow` (start without the model, opening written once, new Retro after an opened one, opening content, agreed points, unknown proposal, exact edited text saved and handed to the next Brief run, undecided blocks, Admin for the Factory document, tickets opened once also after an error, dropped ticket) and of the Memory documents' who-may-save and line limit (through `save_document_action` and `memory_view`; the store's own cases are in `tests/store/memory.rs`) are among them.
