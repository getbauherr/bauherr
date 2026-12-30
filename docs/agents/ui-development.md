# UI development

Notes for agents and contributors who change the Bauherr UI. The user guide is [docs/ui.md](../ui.md). Tokens and patterns are in [DESIGN.md](../../DESIGN.md).

## Layout

`web/src/router.tsx` lists the routes, `web/src/routes/` holds one folder per page, `web/src/components/` the shared components (`ui/` shadcn, `assistant-ui/` chat), `web/src/api/` the client and the generated types.

## Rules

- A page gets its data from the JSON API in its route loader. An endpoint a page polls reads only the database; forge and gateway reads belong to jobs or explicit actions.
- Add a page as a route in `router.tsx` with its component in `routes/`. Add a sidebar entry only for daily-business pages.
- `bun run --filter web tokens` compiles `docs/design/tokens.json` to CSS; `dev`, `build` and `test` run it first. Use Tailwind utilities and the components in `components/ui`; DESIGN.md has the component map.
- Fonts are vendored in `web/src/fonts/`, so the build needs no network.
- Never edit `web/src/api/generated`; `cargo test` writes it.

## Run and test

```bash
docker compose up -d
bun run --filter web dev
bun run --filter web test
```

The Vite dev server proxies `/api`, `/mcp` and `/auth` to `localhost:3000`. Tests run with `bun test` and happy-dom from `web/tests/`.
