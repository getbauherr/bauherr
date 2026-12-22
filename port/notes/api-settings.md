# Slice api-settings: notes

Code: `crates/server/src/api/forms.rs` (`FormState`, `FormError`, `FormBody`), `crates/server/src/api/settings/` (`mod.rs` holds the reads of before, the write routes sit in `own`, `workspace`, `connections`, `people`, `products`, `readiness`, `support`). Rows 83 to 85, 88 to 119 of `api.md` 2.10; 86 and 87 stay in `api::auth`.

## Public API

- `forms::FormState { saved, error, fields, notice, redirect }`, builders `saved()`, `notice(s)`, `redirect(to)`, `error(s)`, `field(path, msg)`, `fields(map)`; ts-rs exports `web/src/api/generated/FormState.ts`.
- `forms::FormResult = Result<FormState, FormError>`: a handler returns it and uses `?` on `settings::Error`, `ApiError`, `GatewayError`, `sqlx::Error`. A refusal is status 200 with the sentence; `NotFound` and database errors keep their own status. `FormError::renamed(error, rename)` maps stored field names to form names, `FormError::account(error)` puts account refusals on the field Payload named.
- `forms::FormBody(settings::Form)`: JSON object of strings (a repeated field an array of strings, `null` skipped); anything else is 400 `Send the form as a JSON object of text.`
- `settings::readiness::{ReadinessActions, Scope, Readiness}`: the seam to the readiness area (see needs).

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `workspace.rs#rotate_key` (TS `rotateKey`) | The new gateway key is stored before the gateway is asked; with the gateway off or failing the Workspace keeps a key the gateway does not know and the page says "gateway management is off" | Call the gateway first, or store in one transaction with the call |
| `connections.rs#verify` (TS `verifyConnection`) | An LLM Connection "verify" is a re-publish (`llm::republish`), the TS no-op `update` that fired Payload hooks; the button shows `saved` even when the key was refused (the outcome is recorded on the Connection only) | Return the recorded `lastError` as the sentence |
| `people.rs#save_bauherr` (TS `githubKnows`) | A login is checked against the first GitHub Connection of the current Workspace only, and an unreachable forge counts as "known" | Check every GitHub Connection, tell the person when the check could not run |
| `FormError::account` (TS `accountError('id', ...)`) | A stale account write answers on the field `id`, which no form shows | Show it as `error` |

## Dropped

| Item | Why |
|---|---|
| `only(user)` of every action, `revalidatePath` | The `Admin` extractor answers 404; the SPA revalidates after `saved` |
| `NEXT_REDIRECT` rethrow in `run` | `FormState.redirect` |
| `deleteSourceMirror`, `deleteProductMirror` before `removeDoc` | Foreign keys cascade (settings notes) |
| Re-check of the creating account in `createWorkspace` (`withLoginLock`, tenants append) | `workspaces::create` adds the membership in its transaction |

## Reduce later

| Item | Why |
|---|---|
| `ReadinessActions` as `Extension<Arc<dyn ..>>` | Replace by a field of `AppState` or a direct call to `crate::readiness` once it exists |
| `Option<Extension<Engine>>` in `products.rs#set_state` | Replace by `state.engine` |
| `verify` probes through `state.forges` (`reader_for`) | See deviations |

## Deviations

- Verify of a forge Connection builds its client through `Forges::forge` (retry policy of the forge kit) and bounds the probe with a 10 s timeout; `Connector::verify` (0 retries) is not reachable from `AppState`. The outcome is stored with `connections::record_verification`; a Connection without secret records `connection <id> has no secret`.
- A form value that is not a string (number, bool, object) is refused with 400; the SPA sends strings (`api.md` 1.3).
- Ids in a path that are no integer answer 404. Ids inside a body that are no integer answer `Not in this Workspace` (TS: `NaN` never matched a row).
- An unknown account in rows 100, 101, 103 answers `{error:"Not Found"}` (Payload's `findByID` message), not 404.
- Rows 114 to 116 answer `Readiness checks are not available on this instance yet.` while no readiness area is plugged in.
- `setProductState` calls `send_deferred` only when an `Engine` extension is on the router.
- `people::create` hashes the temporary password with argon2id (12 random bytes, base64url, as the TS password).

## Needs from other slices

- `AppState.engine` (parallel slice): in `crates/server/src/api/settings/products.rs#set_state` replace the parameter `engine: Option<Extension<Engine>>` and the `if let (true, Some(Extension(engine)))` by `if activated { state.engine.send_deferred(product).await.map_err(|e| ApiError::Internal(Box::new(e)))?; }`. Until then `.layer(Extension(engine))` on the router does the same.
- `crate::readiness` (readiness slice): an implementation of `settings::readiness::ReadinessActions` (`proposed_change`, `refresh`, `open_ticket`), then `Extension(Arc::new(it) as Arc<dyn ReadinessActions>)` on the router, or fold it into `AppState` and call it in `readiness.rs`.
