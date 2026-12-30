# Slice run-tools: notes

## What exists

| Where | What |
|---|---|
| `crates/server/src/mcp.rs` | `routes()` (`POST /mcp`), `PROTOCOL_VERSIONS`, `MAX_BODY_BYTES`, `MAX_BATCH` |
| `crates/server/src/runs/tools/mod.rs` | `call_tool(&Deps, &Caller, name, &Value) -> Result<String, ToolError>`, `tool_list(&Caller)`, `Tool`, `Deps { state, engine }`, `Caller::{Agent, Person}`, `Agent { workspace, key_id }`, `ToolError::{Refused, Internal}`, `AGENT_INSTRUCTIONS`, `IDLE_PAUSE_MINUTES` |
| `crates/server/src/runs/tools/pack.rs` | `context_pack(&Deps, &Run, deliver) -> ContextPack`, `module_of(&Run)`, the pack part types and their limits |
| `crates/server/src/runs/tools/tools.json` | The tool list of the TypeScript server (name, access, description, input schema), exported with bun and frozen |
| `crates/server/src/runs/leases.rs#heartbeat` | Takes the typed `Heartbeat { now, step: Option<&StepInput>, criteria: Option<&CriteriaChecks> }` and builds the stored step itself |
| `crates/core/src/runs/steps.rs#read_step` | A value that is neither a sentence nor a typed step is one issue `Invalid input`, as the zod union reported it |
| `crates/core/src/runs/schema.rs` | `StoredContext`, `StoredMemory`, `AgentsFile` can be read back from `stage_runs.context` |

One file per tool under `runs/tools/`: `connect`, `next_work`, `heartbeat`, `search`, `attach_proof`, `fetch_file`, `ask`,
`finish` (`submit`, `release`), `decide`; `input` holds the shared readers, `context` and `source` the pack parts,
`handover` the comment hand-over.

## rmcp or hand-written

Hand-written JSON-RPC, about 390 lines in `mcp.rs`; `rmcp` stays unused and can leave the workspace dependencies.

- The endpoint is stateless and answers JSON only: four methods (`initialize`, `ping`, `tools/list`, `tools/call`) and
  the notifications. No session, no stream, no resumption.
- The wire has to match the TypeScript SDK byte for byte: member order of the envelope
  (`{"result":…,"jsonrpc":"2.0","id":…}`), the transport refusals with `"id":null`, the sentences and their status codes,
  the version negotiation. `rmcp` has its own for all of these, and its tool schemas are derived from Rust types, while
  the schemas here are the frozen zod output.
- `tests/mcp/wire.json` holds 106 exchanges recorded from the TypeScript route with the real SDK (among them the
  handshake of Claude Code: `initialize` with its capabilities, a stray `Mcp-Session-Id`, `tools/list` with a cursor,
  `_meta` in params); the test replays them and compares status and body as text.

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `runs/tools/next_work.rs#run` (TS `tools.ts#nextWork`) | The claim is committed before the pack is built. Only a missing module gives the run back; any other failure of the pack leaves the run claimed until the lease expires | Release on every pack error |
| `mcp.rs#handle` (TS: the SDK transport) | A batch may hold 100 `fetch_file` calls: a body of a few kilobytes is answered with up to 100 files of 10 MB as base64 in one response held in memory | Answer at most one `tools/call` per batch, or cap the size of an answer |
| `runs/leases.rs#heartbeat`, `authorize` | Neither looks at `lease_expires_at`: a run whose lease ran out but that no sweep has expired yet still takes heartbeats and proofs | Already in `store.md` |

## Dropped

High confidence dead; not ported.

| Item | Why |
|---|---|
| `Contexts`, `Access` exports of `tools.ts`, the zod row schemas of the pack queries | Only their definitions exist; rows are `FromRow` structs |
| The SDK server object per request (`McpServer`, `registerTool`, transport) | `mcp.rs` answers directly |

## Reduce later

Ported; delete when the condition holds.

| Item | Condition |
|---|---|
| `IDLE_PAUSE_MINUTES` | Only the instructions name it and the sentence is a literal; delete with the test in `tests/mcp.rs` |
| `decide` among the run tools and `Caller::Person` | When the personal API key folds into agent keys (see `auth.md`) |
| `runs/tools/handover.rs` | A borrowed copy of `core/requests/handover.ts`; delete when `crate::requests` has `unseen` and `hand_over` |
| `ClientSessionMissing` in `connect`: `clientSession` is optional in the schema and refused afterwards | When the schema may change: make it required |
| `AgentsFile.cut` in the frozen context | Never read: the pack reads the text and its flag anew. Drop it when `stage_runs.context` may change shape |
| `ClaimInput.executor` as `Option` | Not this slice; `next_work` always passes `Some(Executor::Session)` |

## Deviations

| Where | TypeScript | Rust | Why |
|---|---|---|---|
| `GET /mcp`, `DELETE /mcp` | 406 or a stream for GET, 200 for DELETE, both after the key check | 405 without a key check | The task; there is no stream and no session |
| A tool that fails inside | The message of the error as the answer | `Something went wrong.` with `isError`, the cause in the log | A database message is not for the agent |
| Invalid `initialize` or `tools/call` params | -32603 with the zod issue dump as message | -32603 with one sentence | The dump is zod's format; no client reads it |
| Request params the SDK schemas refuse beyond `protocolVersion`, `capabilities`, `clientInfo`, `name`, `arguments`, `_meta` | -32603: a `cursor` that is no text, a capability that is no object, a `task` on `tools/call` | Taken | No client sends them: the server announces only `tools` |
| Two requests with one id in a batch | One answer | Both answered | A quirk of the SDK's request map |
| Several requests in one batch | Answered at once | Answered one after the other | Same answers, no pool pressure from one caller |
| Issues of unknown keys and record keys | In the order of the caller's JSON | Sorted | `serde_json::Value` without `preserve_order` |
| `agent_sessions.public_id` | `randomUUID()` in the server | `gen_random_uuid()` in the insert | Same format, one statement |
| `attach_proof.url` | `new URL()` | `reqwest::Url::parse` | Both WHATWG; the trimmed text is stored, not the normalised one, as before |
| Body size | The SDK reads the whole body, then counts | Read stops at 4 MiB; any failure to read answers 413 | Same answer for the caller |

## Needs from other slices

| File | Change |
|---|---|
| `crates/server/src/state.rs` | `pub engine: Engine` on `AppState`; then `mcp.rs#engine_of` becomes `state.engine.clone()` (today it builds `Engine::new(state, None, Arc::new(Unwired))` per request) |
| `crates/server/src/requests` (when it exists) | `pub async fn unseen(&mut PgConnection, record_id) -> Result<Vec<RequestComment>>` and `pub async fn hand_over(&PgPool, record_id, run_id) -> Result<Vec<RequestComment>>`; then `runs/tools/handover.rs` is deleted and `heartbeat.rs`, `pack.rs` import from there |
| `crates/server/src/views/borrowed.rs` | `load_intake_facts` and `comment_file_rows` are used from here; re-point the two imports (`runs/tools/pack.rs`, `runs/tools/handover.rs`) when intake and requests own them |
| Runner bridge (`bauherr_runner::Server` impl) | Use `Heartbeat { step: Option<&StepInput>, criteria: Option<&CriteriaChecks> }` and `runs::tools::pack::context_pack(deps, run, true)` for the pack of a Runner run |
| Root `Cargo.toml` | `rmcp` can be removed from `[workspace.dependencies]` |

## For the integrator

- Merge hot spots: `runs/leases.rs` (`Heartbeat` fields, `heartbeat` body) with `tests/leases/hold.rs` adapted to it;
  `api/mod.rs` (one `.merge(crate::mcp::routes())` in `router()`, outside `/api`); `crates/server/Cargo.toml`
  (`serde_json` feature `raw_value`, for the frozen schemas); `crates/core/src/runs/{schema,steps}.rs`.
- `runs/tools.rs` became the directory `runs/tools/`.
- Tests need the feature `fake-forge` (they stand on `tests/engine_support`): `tests/mcp.rs`, `tests/run_tools.rs`.
- Fixtures recorded from TypeScript with bun: `tests/mcp/wire.json` (the SDK route), `tests/run_tools/refused_input.json`
  (103 zod refusals), `src/runs/tools/tools.json`. Regenerate them only from the TypeScript side.
- No tool holds a pool connection across an engine call: `submit`, `release`, `ask`, `decide` check the Workspace on the
  pool and then call the engine; `next_work` commits the claim first.
