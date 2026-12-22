# gateway and secrets slice

## Defects (ported as is)

- `archiveWorkspace` nulls `gateway_key`; restore does not bring it back. A restored workspace needs `ensure_key` again. Fix: keep the key on archive, or re-ensure on restore.
- `ensureKey` reuses the session key when the file exists. Fix: rotate on workspace delete.
- Price model list order is insertion order in TS; the port sorts alphabetically (BTreeMap). Display only.
- `render_models` sorts by byte order, TS used `localeCompare`. Slug characters are `[a-z0-9-]`, so the order is the same in practice.

## Behaviour changes (schema decision needed)

- The old `run_model_cost` and run cost columns (`requests`, `failed`, tokens) were `numeric` and kept fractional shares of a request; the view summed, then rounded. `port/design/schema.md` makes them integer, so the port rounds per run and model row at write: a request shared by three Runs now counts 0 instead of 1. Fix if exact totals matter: `numeric` or `double precision` columns in `run_model_cost`.
- `GatewayLlm` reports an unset tier without a provider Connection and an unreadable gateway key as `ModelUnavailable` (TS threw a plain Error); only a missing gateway URL or key is `ModelNotConnected`.

## Dropped (dead, high confidence)

- `completeCheap`.
- `ensureManaged` `tracing` argument and `applyTracing`.
- `gatewayPublicUrl` (replaced by `GatewayConfig::public_url`).
- The re-export hub in the TS gateway module.

## Reduce later (ported, medium or low confidence)

- Price model list and the `changed` price diffs (low).
- Ambient, IAM and Entra presets: product decision pending.
- `cost-outside:<ws>` state stays in USD JSON; the rest of the cost path is micro-USD.

## Integration

- New workspace deps: `serde_yaml_ng`, `tempfile` (dev). `Cargo.lock` changed.
- `gateway.rs` became `gateway/mod.rs`.
- `gateway/instance_state.rs` (`get_state`, `set_state`) may overlap `store.rs`.
- `Attribution` (run attribution) is a trait; `core::runs` supplies the impl.
- `Gateway::check` health probe forces port 15021, path `/healthz/ready`. The usage test binds 15021 and skips if taken.
- A missing required provider field is a `RenderError`; TS wrote "undefined".
- `write_private` creates the file 0600 from the first byte and re-applies 0600 on an existing one, so an operator's mode on `BAUHERR_SESSION_KEY_FILE` is not kept (TS kept it).
