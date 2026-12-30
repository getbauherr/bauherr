# Architecture

One binary, `bauherr`, one React single-page app and one Postgres 17 database. The gateway is a separate container.

## Processes

| Process | Command | Does |
|---|---|---|
| Server | `bauherr serve` | The SPA, the JSON API under `/api`, sign-in under `/auth`, MCP at `/mcp`, forge webhooks. |
| Worker | `bauherr worker` | Runs the schedules and queued jobs, and hosts the Runner pool. It ticks every 5 seconds under a database advisory lock. |
| Migrate | `bauherr migrate` | Applies the migrations and exits. |
| Gateway | agentgateway | Every model call. See [gateway.md](gateway.md). |
| Database | Postgres 17 | The truth for factory state. |

The schedules: `reclaim-jobs`, `resync-knowledge`, `watch-gateway`, `refresh-prices`, `purge-workspaces`, `expire-runs`, `sync-mirror`, `intake-sweep`, `check-readiness`, `advance-releases`, `measure-cost`, `prune-request-logs`.

The Runner starts each agent as the `claude` CLI in a shallow clone, with its own system user, a credential proxy and hooks. See [runner-isolation.md](runner-isolation.md).

## Data flow

```mermaid
flowchart LR
  F[Forge] -- webhook or poll --> M[Mirror]
  M --> I[Intake]
  I --> E[Engine]
  E --> R[Runs]
  R --> Ru[Runner] & S[Agent sessions over MCP]
  Ru & S --> E
  E --> W[Forge writer]
  W --> F
```

1. A webhook or a poll makes the factory re-read the forge. A webhook carries no state of its own.
2. The mirror stores issues, comments, pull requests, reviews and checks.
3. Intake selects issues by a rule in code and creates a record.
4. The engine folds the record's events into its state and applies the lifecycle rules. All writes of one record hold its lock.
5. A run is worked by the Runner or by an agent session. Its result must match a schema before it counts.
6. Only the forge writer writes to the forge. It refuses while a Product is `observing`.

## Code

| Crate | Content |
|---|---|
| `bauherr-core` | Pure rules: record, events, lifecycle, stages, view derivations. |
| `bauherr-forge` | The forge port, GitHub, GitLab, fake forge. |
| `bauherr-runner` | One run: clone, agent, proxy, guards, uid pool. |
| `bauherr-server` | The binary: API, MCP, engine, mirror, forge writer, jobs, gateway, CLI, import. |

Fixed rules:

- Layering is the crate graph: `core` has no IO dependency; only the forge writer can construct the write capability (`ForgeWriter`).
- SQL is static `sqlx::query` / `query_as` (no `query!` macros); database tests use `#[sqlx::test]`.
- Secrets at rest are `enc:v1:` + base64(iv 12, tag 16, ciphertext) with the SHA-256 of `ENCRYPTION_KEY` as key, so imported values decrypt.
- `SECRET_KEY` keys the HMAC of request file and picture links over fixed input strings, so links already posted on a forge keep working.
- The schema is [schema.md](https://github.com/getbauherr/bauherr/blob/main/docs/schema.md); a change is a new numbered migration. The HTTP contract is [api.md](https://github.com/getbauherr/bauherr/blob/main/docs/api.md).

## API and app

The SPA in `web/` is built into static files that the server serves. It talks to the JSON API with the session cookie. A write must come from the `PUBLIC_URL` origin. The TypeScript types of the API are generated from the Rust types into `web/src/api/generated`.

## MCP

`/mcp` serves the factory tools over streamable HTTP to agent sessions, authenticated by an agent key or a personal API key.
