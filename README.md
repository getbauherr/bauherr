<div align="center">

<h1>Bauherr: an open-source AI software factory</h1>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg">
  <img src="docs/assets/banner.svg" alt="Bauherr: a ticket moves from Intake through Brief to a card where you decide, then Build, Verify, Ship and Done" width="900">
</picture>

**Agents take your tickets from issue to verified pull request. You decide on three cards.**<br>
Bauherr connects to the forge you already use. Agents write a Brief, build, review and verify. You approve the Brief,
accept the Result and answer Questions. Self-hosted, with an audit trail and a budget per Workspace.

![Status: pre-release](https://img.shields.io/badge/Status-pre--release-orange)
[![CI](https://github.com/getbauherr/bauherr/actions/workflows/ci.yml/badge.svg)](https://github.com/getbauherr/bauherr/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/getbauherr/bauherr?logo=github&label=release)](https://github.com/getbauherr/bauherr/releases/latest)
[![Website](https://img.shields.io/badge/Website-getbauherr.dev-2552c4)](https://getbauherr.dev/)
[![Licence: Apache-2.0](https://img.shields.io/github/license/getbauherr/bauherr)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-axum-000?logo=rust)](https://www.rust-lang.org/)
[![PostgreSQL](https://img.shields.io/badge/PostgreSQL-17-4169e1?logo=postgresql&logoColor=white)](https://www.postgresql.org/)
[![Docker image](https://img.shields.io/badge/ghcr.io-getbauherr%2Fbauherr-2496ed?logo=docker&logoColor=white)](https://github.com/getbauherr/bauherr/pkgs/container/bauherr)
[![Platforms](https://img.shields.io/badge/platform-amd64%20%7C%20arm64-lightgrey)](https://github.com/getbauherr/bauherr/pkgs/container/bauherr)
![MCP](https://img.shields.io/badge/MCP-server-6b4fbb)
![Claude Code](https://img.shields.io/badge/Claude_Code-d97757)

[Why?](#why-bauherr) •
[How it works](#how-it-works) •
[Screens](#screens) •
[Quick start](#quick-start) •
[Status](#status-and-roadmap) •
[FAQ](#faq) •
[Contributing](#contributing)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshot-factory-dark.png">
  <img src="docs/assets/screenshot-factory.png" alt="The Factory view: tickets by stage from Intake to Done, filters, a strip of what holds up work and send-back loops" width="900">
</picture>

</div>

> [!WARNING]
> **Pre-release.** Bauherr builds itself, but the data model can still change between versions. Back up the database
> before you upgrade, and read what an agent proposes before you approve it.

## Why Bauherr?

*Bauherr* is German for the person who commissions a building and signs off on the work, not the one who lays the bricks.
That is the role you get.

- **You decide on three cards.** Brief, Result and Question. Each shows the ask, a recommendation and the real options, and takes a free comment.
- **Low risk goes through.** A rule in code approves a Brief with no open decision, no one-way door, no risk area and no visible change.
- **Pictures first.** A Brief for a visible change carries mockups. A Result shows before and after per screen.
- **Nobody checks their own work.** A review run and a verifier run check every patch. Neither built it, and the server refuses a verdict without proof per criterion.
- **Your tickets stay in your forge.** GitHub or GitLab is mirrored into the factory database, which is the truth for factory state. One module writes to the forge.
- **Cost is measured.** Every agent request passes through a bundled gateway with the Workspace's own provider key and budget. Insights shows time and cost per ticket.
- **Small to run.** One binary, Docker and Postgres 17.

## How it works

A ticket moves through six fixed stages. Three roles work them: builder, reviewer and verifier.

```mermaid
flowchart LR
  I[Intake] --> B[Brief]
  B --> Bu[Build]
  Bu --> V[Verify]
  V --> S[Ship]
  S --> D[Done]
  B -. "approve Brief" .-> You((You))
  S -. "accept Result" .-> You
  V -. "back to Build" .-> Bu
```

| Stage | What happens |
|---|---|
| Intake | Code selects the issue. A model checks it and asks the reporter one numbered round of questions when something is missing. |
| Brief | The builder writes the goal, up to seven criteria a user can observe, the risk and the plan. You approve it, or the risk rule does. |
| Build | The builder implements the Brief and opens a pull request. |
| Verify | A reviewer reads the diff. Then a verifier checks each criterion against proof. |
| Ship | The factory merges. You accept the Result. Production approval is a switch per Product. |
| Done | The ticket is closed. |

Three verify rounds, two reporter rounds and two failed runs are the caps. Then the ticket stops on a Question card. **Back to Brief** returns a ticket from Build or Verify with a note.

Agents run as Claude Code sessions over MCP, or in the headless Runner. A Product picks one executor.

**Memory** is three markdown documents: factory, workspace and product. Parts of them go to each run. Only you or a Retro change them. A Retro is a conversation about a range of tickets that proposes changes; you apply or drop each one.

**Bring a project you already have.** Connect the repositories, import all issues and open pull requests, take a first look, then switch on. Nothing is written to the forge until you switch on. An open pull request that closes an issue and comes from a trusted author enters at Verify.

Glossary: [CONTEXT.md](CONTEXT.md). Standing on the shoulders of others: [Credits](docs/references.md).

## Screens

<table>
  <tr>
    <td width="50%"><img src="docs/assets/screenshot-inbox.png" alt="Inbox grouped into waiting on you and agents working"><br><sub><b>Inbox</b>: who has to act</sub></td>
    <td width="50%"><img src="docs/assets/screenshot-ticket.png" alt="A ticket with a Brief card: the goal, a decision with a recommended option and the Approve Brief button"><br><sub><b>Ticket</b>: the card that waits for you</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/assets/screenshot-insights.png" alt="Insights with time per stage and cost per stage"><br><sub><b>Insights</b>: where time and money go</sub></td>
    <td width="50%"><img src="docs/assets/screenshot-readiness.png" alt="Product page with the readiness list: gaps, unknowns and one passed check"><br><sub><b>Repo readiness</b>: fix the gaps first</sub></td>
  </tr>
</table>

## Quick start

Requirements: Linux host (amd64 or arm64) with Docker and Compose. No clone, no Node.

Install from the image. The install folder is mounted at the same path inside the container, and `--network host` lets the installer check the ports:

```bash
dir="$PWD/bauherr"; mkdir -p "$dir"
docker run --rm --network host -v /var/run/docker.sock:/var/run/docker.sock -v "$dir:$dir" \
  ghcr.io/getbauherr/bauherr:latest bauherr init --yes --dir "$dir"
```

`init` writes `compose.yaml`, `deploy/` and a mode-600 dotenv file with generated secrets, then starts the stack. `--port`, `--gateway-port` and `--url` set ports and the public URL. A localhost public URL means polling; a public URL also takes webhooks.

With the `bauherr` binary on the host, the same commands run without the `docker run` wrapper:

| Command | Does |
|---|---|
| `bauherr init` | Writes the install files and starts the stack. |
| `bauherr up` | Starts an installed stack; installs with the defaults if there is none. |
| `bauherr down [--volumes]` | Stops the stack. `--volumes` deletes the data. |
| `bauherr status` | Shows the state of the stack. |
| `bauherr upgrade` | Rewrites the install files to this binary's version and restarts. Keeps ports, URL and secrets. |
| `bauherr serve` | UI, JSON API and MCP on one port. |
| `bauherr worker` | Schedules, jobs and the Runner. |
| `bauherr migrate` | Applies the database migrations. |
| `bauherr import --from <url>` | One-off import from a TypeScript-version database. |

From a source checkout:

```bash
git clone https://github.com/getbauherr/bauherr.git && cd bauherr
docker compose build && docker compose up -d
```

> [!IMPORTANT]
> A fresh install has no account. `bauherr seed --dir <folder> --anthropic-key-file <file> --admin-password-file <file>`, with `BAUHERR_ADMIN_EMAIL` and `GITHUB_TOKEN` set, creates the first Admin together with the `getbauherr` Workspace; there is no other first-run step. `bauherr import` brings the accounts of an old instance ([docs/operations.md](docs/operations.md#import)).

## Connect your own Claude Code session

Run the roles from your laptop instead of the Runner. Create an agent key under **API keys** in the user menu, then add the MCP server:

```bash
claude mcp add --transport http bauherr http://localhost:3000/mcp --header "Authorization: Bearer $(cat ~/.config/bauherr/mcp-key)"
```

Start Claude Code and say:

```text
Connect to the factory as builder and work until told to stop.
```

The session calls `connect` with a role (builder, reviewer or verifier), then loops on `next_work`. It shows as working, idle or offline. Agent keys cannot decide a card. `connect` takes the model the session runs on. The tools are `connect`, `next_work`, `heartbeat`, `search`, `attach_proof`, `fetch_file`, `ask`, `submit`, `release` and `decide`. `ask` takes a question with 2 to 4 plain options (notes to the agent; options that promise a factory action such as waive, drop, accept or pass are refused) and an optional `suggestion` `{choice, criteria?}` with `choice` `drop-criteria` (needs `criteria` ids), `accept-anyway` or `back-to-brief`: the card shows it as the recommended option, prefilled, and one click runs it through `decide`. A suggestion the ticket's stage does not allow is refused with the same rules as `decide`.

`heartbeat` takes `step` (a sentence, or `{text, kind, planStep?, output?, status?, files?}` with `kind` thinking, read, edit, command, test, error, question, steer or note; `output` keeps its last 4 KB) and `criteria` (`[{id, status}]`, `met` or `open`: the builder's own check, which the verifier confirms later). The ticket shows the typed steps as the run timeline, `planStep` as the plan's "N of M" and `criteria` as ticked boxes.

To work several tickets from one session, connect with a capacity of 1 to 4. For each run the session starts one subagent from `pack/agents/bauherr-builder.md` on the tier the context pack names, in its own worktree. A run that stops heartbeating is requeued.

## Documentation

| What | Where |
|---|---|
| Processes and data flow | [docs/architecture.md](docs/architecture.md) |
| Environment, health, backup, import, upgrade | [docs/operations.md](docs/operations.md) |
| Sign-in, OIDC, API keys | [docs/auth.md](docs/auth.md) |
| Gateway, providers, budgets | [docs/gateway.md](docs/gateway.md) |
| Using the factory | [docs/ui.md](docs/ui.md), [docs/inbox.md](docs/inbox.md), [docs/requests.md](docs/requests.md) |
| Roles, rules, skills | [pack/](pack) |
| Provider credentials and data flows | [docs/legal.md](docs/legal.md) |
| Working on the code | [CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md) |
| Everything else | [docs/README.md](docs/README.md) |

## Status and roadmap

Pre-release. The factory builds Bauherr itself. The server, Runner and CLI were moved from TypeScript to Rust; differences are listed in [docs/port/behaviour-changes.md](docs/port/behaviour-changes.md), known problems in [docs/port/defects.md](docs/port/defects.md).

## FAQ

<details>
<summary><b>What does it cost?</b></summary>

The software is free (Apache-2.0). You pay your model provider. Every Workspace has a budget in the gateway, and a run that exhausts it ends. Insights shows cost per ticket, stage, model and role.
</details>

<details>
<summary><b>Which models and providers can it use?</b></summary>

Roles pick a tier (`cheap`, `standard`, `strong`) in `pack/pack.yaml`. The Workspace maps each tier to a model. The Runner runs the Claude Code CLI. The gateway fronts the provider you configure under Connections. Credentials must be API keys, see [docs/legal.md](docs/legal.md).
</details>

<details>
<summary><b>Where do my code and tickets live?</b></summary>

In your forge. Agents work in a fresh shallow clone and open a pull request. Bauherr mirrors issues, comments, pull requests and checks into its own Postgres, which is the truth for factory state. It writes to the forge through one module.
</details>

<details>
<summary><b>What leaves my server?</b></summary>

Prompts and the code an agent reads go to the model provider you configured, and requests go to your forge. The gateway stores no prompts. Details: [docs/legal.md](docs/legal.md).
</details>

<details>
<summary><b>Does it work with GitLab?</b></summary>

Yes. A GitLab Connection works next to GitHub. GitLab cannot report required checks, so Repo readiness shows that row as unknown.
</details>

<details>
<summary><b>How do I stay in control?</b></summary>

You approve every Brief the risk rule does not approve and accept every Result. Production approval is a switch per Product. Agent keys cannot decide a card.
</details>

<details>
<summary><b>How do I stop a run?</b></summary>

A ticket that fails twice or uses up its verify rounds stops on a Question card: retry, give one more round or discard. Archive hides a ticket and releases its run.
</details>

## Contributing

Open an issue before large changes. No CLA and no sign-off; contributions are Apache-2.0. See [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in public issues.

## Licence

[Apache-2.0](LICENSE); third-party notices in [NOTICE](NOTICE). The image ships the unmodified Claude Code CLI, which is under Anthropic's Commercial Terms. Every Workspace must bring its own provider credential and API keys only; operators should read [docs/legal.md](docs/legal.md). Not legal advice.
