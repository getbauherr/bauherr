# Integration to-do (collected from slice reports; closed by the wiring stage)

- ~~`api/health.rs` `probe`: treat any HTTP answer as alive (a stale schedule must not fail the container healthcheck).~~
- ~~`Config.public_url`: tell "set" from the default so `oidc::missing` can report `PUBLIC_URL`.~~
- ~~`serve`: warn at start when `TRUSTED_PROXY_HOPS=0` (per-IP sign-in limit is off).~~
- ~~`main.rs`: `serve` and `worker` are still "not implemented"; add `bauherr hook pre-tool-use --policy <json>` calling `bauherr_runner::guards::pre_tool_use`.~~
- ~~`AppState`/`main`: construct `Gateway`, `GatewayLlm`, the real `Forges`, the real `Merge`.~~
- ~~`GET /api/me`, `POST /api/workspace/select` (cookie `bauherr-ws`).~~
- ~~MCP auth: `keys::resolve_agent_key` + `keys::may_use`, fall back to `keys::resolve_api_key`; refusal is JSON-RPC -32001 with `WWW-Authenticate: Bearer`.~~
- ~~Settings routes call `people::create/update/unlock/assert_another_admin`, `keys::mint/list/revoke_agent_key`; shared `FormState` type.~~
- Webhooks call `accounts::find_by_forge_login` (no caller yet).
- Role matrix test (`tests/auth_matrix.rs`): list every route; fail on an unlisted one. Every new route file adds its rows.
- ~~Jobs: sweep expired sessions.~~
- ~~`core::stages::Texts` needs an implementation: `questions_body` (core intake), `review_text` (core text/review).~~
- ~~Gateway cost: `Attribution` implementation from `core::runs`~~; decide `run_model_cost` requests/failed/tokens integer vs numeric.
- ~~Store hooks call `Gateway::render_models`, `ensure_key`, `delete_key`.~~
- ~~Runner `Server` implementation: claim order, `Work.files`, sealed facts, PR opening inside `submit`, `LeaseLost`, `Held`.~~
- ~~`RetroView` carries `opening: Opening` (the SPA needs it)~~; web: `GET /api/refs` once per shell load; `GET /api/me` on every navigation.
- ts-rs export replaces the hand-reduced types in `web/src/core` and `web/src/api/types`.
- Image: run users 10001..10032, pinned `claude`, `web/dist` and `pack/` at the working directory; run the 5 root-only runner tests (`--ignored`) in a root container.
- Per-slice notes in `port/notes/*.md` are merged into `port/DEFECTS.md` and `port/REDUCE-LATER.md` at the end.
- `knowledge::Knowledge.forges`: `forge_io::reader` exists now; replace it with the reader's per-connection read view (`list_files`, `get_file`).

## Open after wire2 (see `port/notes/wire2.md`)

- `api/settings/products.rs#set_state`: drop `Extension(engine): Extension<Engine>`, call `state.engine.send_deferred(product)`. No layer provides the extension: the live route answers 500.
- `api/settings/readiness.rs`: an `impl ReadinessActions` over `crate::readiness` (`state.writer`, `releases::ReleaseStates`) and its `Extension` layer; until then rows 114 to 116 answer "not connected".
- `POST /api/alerts/{product}`: route over `alerts::{authorise, handle_alert}` with `state.writer` and `state.alert_limits`.
- `api/tickets.rs`, `api/files.rs`: import `steer::find_steer_conversation` and `requests::find_request_conversation`; then delete `views/borrowed.rs`.
- Routes still to add in `api/`: releases (rows 65 to 71), ticket actions (rows 19 to 26), retro and memory (rows 51 to 64), row 80 readiness in `ProductPageView`; one shared `ActionResult`.
- `seed.rs` and the `fake-forge` parts of `state.rs`/`main.rs`: the shared fake forge and `FakeRetroModel` for `BAUHERR_E2E_FAKE_FORGE`; `AppState::live` still refuses the flag.
- Root-only runner tests: the fixture of `a_daemon_of_the_run_user_is_dead_before_the_push_token_is_used` was changed without a run; run the 5 with `--ignored` in a root container.
- Ship: a Rust replacement for `eval:intake`, browser e2e, docs for `bauherr init` from the image.
