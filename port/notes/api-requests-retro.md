# Port notes: api-requests-retro

Write rows of api.md 2.4 (`api/requests/write.rs`: 33, 36, 37, 38, 40), rows 51 to 64 (`api/memory.rs`, `api/retro.rs`) and row 123 (`api/alerts.rs`). Tests: `api_{requests_write,retro,memory,alerts}.rs`, rows in `auth_matrix.rs`.

## Public API

- `api::requests::writer(&AppState) -> ForgeWriter` (own writes into the Mirror) and `typed(body, otherwise)`.

## Deviations

- `AlertLimits` is a router `Extension` made in `alerts::routes()`, until it is a field of `AppState`.
- `auth_matrix.rs` got the groups `Refused(status)` (resource or body the route refuses) and `Token`.
- A comment refused by the message store (empty, too long, a foreign file) answers 200 `{error}`, as the TypeScript `UploadRefused` branch.
- A JSON body over 1 MiB answers 413 on every typed route.
- The alert body cap is applied while reading; `Content-Length` is not looked at first.

## Needs

- `state.rs`: a field `alert_limits: Arc<crate::alerts::AlertLimits>` set to `Arc::default()` in `AppState::with`; then `api/alerts.rs` reads it and drops the `Extension`.
