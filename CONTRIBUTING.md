# Contributing

Contributions are licensed under Apache-2.0 (Section 5: inbound = outbound). No CLA, no sign-off.

Open an issue before large changes. Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in public issues.

Setup, commands, layout and code conventions: [AGENTS.md](AGENTS.md). You need Rust (the version in `rust-toolchain.toml`), Bun 1.4, Node 24 and Docker.

## Run it locally

```bash
docker compose build && docker compose up -d
```

For work on the web app, keep the server on port 3000 and start Vite, which proxies `/api`, `/mcp` and `/auth` to it:

```bash
bun run --filter web dev
```

## Adding a migration

Add one file `crates/server/migrations/NNNN_slug.sql` with the next number. Never edit a migration that has been released. `bauherr migrate` applies them; `#[sqlx::test]` applies them to every test database.

## Adding a provider

Presets live in `crates/server/src/gateway/providers/`.

1. Add a variant to `Preset` in `mod.rs`.
2. Add its `Def` in `defs.rs`: `auth` (`File`, `Inline` or `Ambient`), `required` config fields, the secret's extension and the hint shown in the Connection form, whether the price catalog lists its models, and the default models per tier (`None` makes the Workspace set `modelByTier`).
3. Render its gateway config entry in `render.rs`.
4. Add cases to `crates/server/tests/gateway_providers.rs`.

## UI changes

Read [docs/agents/ui-development.md](docs/agents/ui-development.md) (rules, tests), [docs/ui.md](docs/ui.md) (pages) and [DESIGN.md](DESIGN.md) (tokens, patterns). Every page meets WCAG 2.2 AA: [docs/accessibility.md](docs/accessibility.md). These rules are about this repository and are not part of the core pack, which names no Product's paths.

## Tests

Test the behaviour and its failure paths. Rust tests run against a real Postgres and the fake forge; web tests run with `bun test` and happy-dom. There is no browser end-to-end suite.
