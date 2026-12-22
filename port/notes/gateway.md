# gateway and secrets slice

## Defects (ported as is)

- `archiveWorkspace` nulls `gateway_key`; restore does not bring it back. A restored workspace needs `ensure_key` again. Fix: keep the key on archive, or re-ensure on restore.
- `ensureKey` reuses the session key when the file exists. Fix: rotate on workspace delete.
- TS writes fractional token counts to a bigint column (would error). The port rounds on write. Fix: round in TS too.
- Price model list order is insertion order in TS; the port sorts alphabetically (BTreeMap). Display only.
- `render_models` sorts by byte order, TS used `localeCompare`. Slug characters are `[a-z0-9-]`, so the order is the same in practice.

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
- `write_private` always chmods 0600, so stale tmp files are fixed.
