# types port notes

The SPA takes its wire types from `web/src/api/generated` (through `web/src/api/types/*.ts` or a re-export in the
`core` file that keeps the logic). Regenerate: `cargo test -p bauherr-core -p bauherr-server --lib export_bindings`.

## Mismatches

| Type | Field | Wrong side | Fix |
|---|---|---|---|
| RequestState, ResumedDraft | `messages[].role`, `files` | Rust ts (`views/draft_state.rs` exported `role: string` copies) | `ts(as = messages::MessageView)`: `ConversationMessage`, `StoredFile` |
| RequestState | `draft` | api.md (`DraftView \| null`); the server always sends one | SPA schema follows the generated `DraftView` |
| SetupRow | `tone` | Rust ts (`string`) | union `ok \| warn \| muted` |
| ConnectionRow | `status` | Rust ts (`string`) | union `failed \| ok \| none` |
| ForgeHealth | `limits` | Rust ts (`JsonValue`) | `ts(as = ForgeLimits)` |
| ForgeLimits | all keys | Rust ts (`T \| null`, always present; keys may be missing) | optional; `resetAt` also nullable |
| FeedRun, FeedEvent | `type` | web (expected on the row type; it is on `FeedItem` only) | `Extract<FeedItem, { type }>` |
| FeedRun, RunView | `status`, `role` | web (`string`) | generated unions |
| NoSession | `role` | web (`string`) | run role union (test fixture) |
| RunStepView | `id` | web (`string`) | `StepId` (test fixture) |
| QuestionView | `options` | web (`readonly`) | mutable array (test fixture) |
| ~20 view fields | `ts(type = "import(../../core/…)")` overrides | Rust ts (pointed at hand-written web types) | structs derive `TS`; overrides removed |

Request bodies and form field names were compared with the Rust DTOs and `Form` keys: no name mismatch.

## Still hand-written in the SPA

- `api/types/requests.ts`: `AnswerRequest`, `PinRequest`, `RetryRequest` (server parses a JSON value, keys match
  `core/refine/answer.rs` and `refine/actions.rs`); `LaneQuery`, `RequestsMoreQuery`, `CandidateQuery` (query strings).
- `ApiErrorBody`, `RepositoryNames` (no Rust struct).
- Settings form types (`forms.ts`) were imported by nobody and are deleted; forms post `Record<string, string | string[]>`.
- zod validators remain in `core` (record, retro, notes, run steps, last check) and in the request and conversation
  clients. Only the conversation ones are tied to the generated types (`satisfies`); whether the browser runs the
  `core` ones was not checked (reduce step).

## Generated files nobody imports

| File | Rust | Sent or read by a route |
|---|---|---|
| AlertResult | `alerts/route.rs` | yes, row 123 (not the SPA) |
| ChangesView | `store/changes.rs` | yes, row 120 (`AutoRefresh` reads `v` itself) |
| HealthBody | `api/health.rs` | yes, row 121 (not the SPA) |
| UploadReceipt | `api/files/upload.rs` | yes, row 46 (runner) |
| NewConversationRequest, NewMessageRequest | `api/files/conversations.rs` | request bodies, rows 41, 43 (SPA posts literals) |
| NewDraftRequest | `api/requests/write.rs` | request body, row 38 (SPA posts a literal) |
| StartRetroRequest | `retro/actions.rs` | request body, row 54 (SPA builds it from field names) |
| MemoryQuery, RetroStartQuery | `retro/memory.rs`, `retro/views.rs` | query strings, rows 51, 53 |
| MessageView, StoredFileView | `views/draft_state.rs` | no (superseded in TS by ConversationMessage, StoredFile) |
| Pair | `core/lifecycle/pairs.rs` | only flattened into ScreenPair |
| QuestionCard | `core/state.rs` `Card` | no (engine state) |
| RunPage, RunPart, RunPull, RunTicket, RunHealth | `views/run.rs`, `core/views/run_health.rs` | no (row 30 sends RunTarget) |
| Ranked, TimelineMark, HealthAction, HealthWord | `core/views` | no |
