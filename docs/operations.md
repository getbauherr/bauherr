# Operations

Install and upgrade commands: [README](https://github.com/getbauherr/bauherr#quick-start). Processes: [architecture.md](architecture.md).

## Environment variables

Read by `serve` and `worker`; defined in `crates/server/src/config.rs`. A `_FILE` variant wins over the plain variable.

| Area | Variables |
|---|---|
| Database | `DATABASE_URL`, `DATABASE_POOL_MAX`, `DATABASE_POOL_TIMEOUT_MS` |
| Secrets | `SECRET_KEY`, `SECRET_KEY_FILE`, `PAYLOAD_SECRET`, `PAYLOAD_SECRET_FILE` (fallback for `SECRET_KEY`), `ENCRYPTION_KEY`, `ENCRYPTION_KEY_FILE` |
| Web | `PORT`, `PUBLIC_URL`, `WEB_DIST`, `TRUSTED_PROXY_HOPS`, `LOGIN_IP_MAX_ATTEMPTS` |
| Sign-in | `OIDC_*`, see [auth.md](auth.md) |
| Factory | `BAUHERR_MAX_RUNS`, `BAUHERR_GIT_BASE_URL`, `BAUHERR_PACK_DIR`, `BAUHERR_FACTORY_REPO`, `BAUHERR_BOT_LOGIN`, `BAUHERR_SESSION_KEY_FILE` |
| Gateway | `GATEWAY_URL`, `GATEWAY_ADMIN_URL`, `GATEWAY_ADMIN_TIMEOUT_MS`, `GATEWAY_PUBLIC_URL`, `GATEWAY_PORT`, `GATEWAY_CONFIG_DIR`, `GATEWAY_DATABASE_URL`, `GATEWAY_UI_URL`, `SESSION_BUDGET_USD`, `BAUHERR_REQUEST_LOG_RETENTION_DAYS`, `BAUHERR_PRICES_REFRESH`, `BAUHERR_PRICES_URL` |
| Logging and build | `LOG_LEVEL`, `BAUHERR_VERSION`, `BAUHERR_REVISION`, `BAUHERR_BUILD_DATE` |

`PUBLIC_URL` must be the address people use: writes from another origin are refused, and OIDC is off without it.

## Health

`GET /api/health` answers `ok`, `version`, `commit` and `startedAt`. It answers 503 with `stale` while a schedule has not run in time. `bauherr healthcheck [--port]` probes it and accepts any HTTP answer. The same facts are in Settings, Health.

## Backup

Back up both databases in the `db` service (`bauherr` and `gateway`) and keep the secrets: without `ENCRYPTION_KEY` the stored Connection credentials cannot be read. An installed stack keeps the secrets in the dotenv file of the install folder; the repository's `compose.yaml` keeps them in the `bauherr-secrets` volume.

```bash
docker compose exec -T db pg_dump -U bauherr -Fc bauherr > bauherr.dump
docker compose exec -T db pg_dump -U bauherr -Fc gateway > gateway.dump
```

Restore into an empty database with `pg_restore`.

## Import

`bauherr import` copies a TypeScript-version database into a new, empty one, once. The old database is only read.

```bash
bauherr import --from <old-database-url> --database-url <new-database-url> --encryption-key-file <file>
```

Before you start:

- Back up the old database.
- Stop the old stack, so nothing changes while you copy.
- Use the same `ENCRYPTION_KEY` as the old instance.
- Create the target database empty. The import creates the schema.

It checks everything first and writes nothing if a check fails; it prints a report. It refuses when:

- the target holds rows or is not a Bauherr schema,
- an event or a record cannot be parsed,
- a value breaks a range, a list of allowed values or a uniqueness rule,
- a secret is stored unencrypted and no `ENCRYPTION_KEY` is given, or the key opens none of the encrypted secrets.

It keeps all ids. It skips rows whose Workspace no longer exists. It does not copy sessions, personal API keys, knowledge search chunks or Payload's own tables. It runs in one transaction.

## Upgrade from the TypeScript version

1. Import the database as above.
2. Start the new stack against it.
3. Everyone signs in once. Passwords stay.
4. Personal API keys are issued again. Agent keys stay valid.
5. Knowledge is indexed again by the next sync.

Differences in behaviour: [port/behaviour-changes.md](https://github.com/getbauherr/bauherr/blob/main/docs/port/behaviour-changes.md).

## Upgrade between versions

Back up, then run `bauherr upgrade` with the new binary. Never downgrade the gateway image, see [gateway.md](gateway.md#never-downgrade-the-gateway-image).
