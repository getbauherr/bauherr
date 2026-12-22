# forge-read notes

Slice: `crates/server/src/forge_io/{reader,limits}.rs`, `forge_io/connect/` (the `Forges` implementation, `lib/connection.ts`, `lib/adapters.ts`).

## Defects

- `core/forge/limits.ts` `hold`: reads the current hold, then writes; two workers can both write. Ported as it is (no lock); a shorter hold can overwrite a longer one written in between. Suggested fix: one `UPDATE ... WHERE paused_until is null or < $new`.
- `core/forge/limits.ts` `connectionOfRecord`: `LIMIT 1` without `ORDER BY` picks any ticket source of a Product with several. Ported with `ORDER BY s.id` (the order `holdOfProduct` already uses).
- `lib/adapters.ts`: `appAuths` never forgets an entry; a rotated App key leaves the old client in the map. Ported (the Rust map is keyed the same way).
- `port/spec/data-model.md` lists `connections.forge_limits` as never written; `core/forge/limits.ts` writes it by raw SQL. The column stays.

## Dropped

- Nothing.

## Reduce later

- `is_git_outage` (the `GIT_OUTAGE` text rule) lives in `limits.rs` for the runner and the server to share; if the runner keeps its own text rule, delete one.
- `Connector::git_token` takes no `Limits` (TS `gitToken(connection, limits)`): the runner's timeout on the installation token call is not carried over.

## Deviations

- `save_budget` takes the budget (`forge.budget()`) as an argument: the Rust kit has no process-wide `budgetOf(key)`; the budget lives in the driver's `Shared`, which `Connector` owns.
- `hold_of_record`, `hold_for_*`, `poll_waits`, `hold_of_product` take `&mut PgConnection` (several statements); the single-statement functions take `impl PgExecutor`.
- `ForgeLimits` reads `resetAt` and the other timestamps as RFC 3339; a stored value that is not a date fails the read where TypeScript compared an Invalid Date (never a hold).
- `Connector::build` caches only GitHub App clients built with default limits (installation token reuse). A client with tighter `Limits` (verify, repository list) is built fresh and fetches its own token. Fix needs `Arc<Auth>` in `GithubConfig` (forge-github owner); review finding left open.
- An empty `apiUrl` is read as unset (TypeScript passed `''` to the GitHub backend).
- `connection_input` returns `None` for a model-provider Connection as well as a missing one; `Forges::forge` answers `NotFound` for both.
- The fake forge (`Connector::with_fake`, feature `fake-forge`) answers after the Connection row is found, like `backendFor` after `connectionInput`; the caller passes the one shared `FakeForge`.
- `ConnectError::Fields` carries the `{path, message}` list of TypeScript's `Error.data.errors`; as `ApiError` it is `Invalid("Connection invalid.")`, the caller that shapes `FormState` reads the list before converting.
