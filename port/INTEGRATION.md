# Integration to-do (collected from slice reports; closed by the wiring stage)

- ~~`api/health.rs` `probe`: treat any HTTP answer as alive (a stale schedule must not fail the container healthcheck).~~
- ~~`Config.public_url`: tell "set" from the default so `oidc::missing` can report `PUBLIC_URL`.~~
- ~~`serve`: warn at start when `TRUSTED_PROXY_HOPS=0` (per-IP sign-in limit is off).~~
- ~~`main.rs`: `serve` and `worker` are still "not implemented"; add `bauherr hook pre-tool-use --policy <json>` calling `bauherr_runner::guards::pre_tool_use`.~~
- ~~`AppState`/`main`: construct `Gateway`, `GatewayLlm`, the real `Forges`, the real `Merge`.~~
- ~~`GET /api/me`, `POST /api/workspace/select` (cookie `bauherr-ws`).~~
- ~~MCP auth: `keys::resolve_agent_key` + `keys::may_use`, fall back to `keys::resolve_api_key`; refusal is JSON-RPC -32001 with `WWW-Authenticate: Bearer`.~~
- ~~Settings routes call `people::create/update/unlock/assert_another_admin`, `keys::mint/list/revoke_agent_key`; shared `FormState` type.~~
- `accounts::find_by_forge_login` has no caller, and the TypeScript has no such lookup: delete it at cleanup.
- `tests/auth_matrix.rs` does not fail on an unlisted route: each new route still has to add its row by hand.
- ~~Jobs: sweep expired sessions.~~
- ~~`core::stages::Texts` needs an implementation: `questions_body` (core intake), `review_text` (core text/review).~~
- ~~Gateway cost: `Attribution` implementation from `core::runs`; decide `run_model_cost` requests/failed/tokens integer vs numeric.~~
- ~~Store hooks call `Gateway::render_models`, `ensure_key`, `delete_key`.~~
- ~~Runner `Server` implementation: claim order, `Work.files`, sealed facts, PR opening inside `submit`, `LeaseLost`, `Held`.~~
- ~~`RetroView` carries `opening: Opening` (the SPA needs it)~~; web: `GET /api/refs` once per shell load; `GET /api/me` on every navigation.
- ts-rs export replaces the hand-reduced types in `web/src/core` and `web/src/api/types`.
- ~~Image: run users 10001..10032, pinned `claude`, `web/dist` and `pack/` at the working directory; run the 5 root-only runner tests (`--ignored`) in a root container.~~
- Per-slice notes in `port/notes/*.md` are merged into `port/DEFECTS.md` and `port/REDUCE-LATER.md` at the end.
- ~~`knowledge::Knowledge.forges`: `forge_io::reader` exists now; replace it with the reader's per-connection read view (`list_files`, `get_file`).~~

## Open after wire2 (checked by glue, `port/notes/glue.md`)

- `eval:intake` (`apps/server/scripts/eval-intake.ts`) has no Rust replacement.
- The browser e2e specs (`apps/server/e2e`) do not run against the Rust server.
