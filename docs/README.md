# docs

Source of getbauherr.dev: the site lives in `docs/site` (Zensical), deployed by `.github/workflows/site.yml`. A new page needs a symlink in `docs/site/docs` and a `nav` entry in `docs/site/zensical.toml`.

| What | Where |
|---|---|
| Processes and data flow | [architecture.md](architecture.md) |
| HTTP API and database schema | [api.md](api.md), [schema.md](schema.md) |
| Running an instance | [operations.md](operations.md), [auth.md](auth.md), [gateway.md](gateway.md), [alerts.md](alerts.md), [deploy.md](deploy.md), [runner-isolation.md](runner-isolation.md), [forge-limits.md](forge-limits.md), [legal.md](legal.md) |
| Using the factory | [ui.md](ui.md), [inbox.md](inbox.md), [requests.md](requests.md), [auto-accept.md](auto-accept.md), [spec/people.md](spec/people.md) |
| Changing the code | [agents/ui-development.md](agents/ui-development.md), [accessibility.md](accessibility.md), [design/](design/README.md) |
| Records of the Rust port | [port/behaviour-changes.md](port/behaviour-changes.md), [port/defects.md](port/defects.md), [port/reduce-later.md](port/reduce-later.md) |
| Decisions and research | [research/](research/), [references.md](references.md) |

Parked features of the earlier design are in the git tag `legacy-final`.

## Style

Say what it is, how to do it, where to look. Short sentences, at most 1500 words per page, no filler words. A fact lives in one page; others link to it.
