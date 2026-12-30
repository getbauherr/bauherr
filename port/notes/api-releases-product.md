# Slice api-releases-product: notes

Routes: `api/releases.rs` (rows 65 to 71), `api/settings/product.rs` (rows 80, 81), `api/settings/readiness.rs` (rows 114 to 116, now direct calls), rows 107 and 118 in `api/settings/products.rs`. `api::releases::forge_writer(&AppState)` builds the route's `ForgeWriter` as `AppState::with` does.

## Defects

| Where | What | Suggested fix |
|---|---|---|
| Row 65 (TS `releases/page.tsx`) | A `product` of another Workspace silently shows the first Product of this one (writes answer 404) | Answer 404 |
| Row 116 (TS `makeReadinessTicket`) | A Product of another Workspace answers `This gap is gone or cannot become a ticket: reload the page.`, not `Not in this Workspace` | Check the Product first |

## Deviations

- `ActionResult` stays `releases::ActionResult`: `api/forms.rs` has no shared one yet.
- `intake::mark_connected` is not called from a handler: `settings::products::add_repository_rows` already sets `connected_at` when `NULL`, inside the repository transaction.
- Row 115 runs `LiveNeighbours` with the risk-suggestion hook set (without it "check now" would suggest no risk areas).

## Needs

| Change | File |
|---|---|
| A process `ForgeWriter` in `AppState`; `forge_writer` then goes | `state.rs` |
| `save_risk_suggestions` hook set in `LiveNeighbours::new` (or wherever the running server builds it) | `mirror/live.rs`, `main.rs` |
| Delete `create_incident_secret`, replaced by `alerts::create_alert_secret` (and its test) | `settings/products.rs` |
| One shared `ActionResult` | `api/forms.rs`, `releases/actions.rs`, `retro/actions.rs` |
