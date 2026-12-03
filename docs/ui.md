# UI

The Bauherr UI is served at `/`. A Bauherr or Admin decides on tickets here and sets up Products.

## Building blocks

Pages use shadcn/ui and assistant-ui. Indigo marks actions and selection, emerald success. See `DESIGN.md` for components, palette and type.

## Shell

Every signed-in page has this frame.

- **Sidebar**: Factory, Inbox, Memory, Insights and Requests. Settings and the user menu sit at the bottom. `Ctrl/Cmd+B` collapses it.
- **Header**: breadcrumb and Search on `Ctrl/Cmd+K`. Search jumps to any page and finds tickets.
- **Workspace switcher**: appears with two or more Workspaces.

A Product owner gets a smaller shell: Requests only.

## Get a ticket through

1. **Connect a project**: add a repository to a Product and switch it on. See Connect a project below.
2. **Intake**: code selects the issue. The factory may ask the reporter one numbered round of questions.
3. **Approve the Brief**: a ticket that needs you opens on its Brief stage. Answer the factory's questions one at a time, then approve the Brief, send it back or discard it. A low-risk Brief is approved by the risk rule and never reaches you.
4. **Build and Verify**: agents build, then a reviewer and a verifier check the patch. You are not asked.
5. **Accept the Result**: the Verify stage shows before and after pictures and proof per criterion. Accept it, or send it back with a note. A Product may let the factory accept low-risk Results itself, see [Auto-accept](auto-accept.md).
6. **Done**: the ticket closes. Production approval is a switch per Product.

## Pages

| Path | What you do |
|---|---|
| `/` | See the Factory view: tickets by stage, filters, holds and loops. |
| `/inbox` | See what waits for you, one row per ticket, each linking to the stage that waits. Keys: `j`/`k` move, `Enter` opens. |
| `/requests` | Follow the requests of one Product, chosen with the switcher by the title. See [Requests](requests.md). |
| `/requests/<id>` | Read one request: whose turn it is, then its story. |
| `/tickets/<id>` | Follow and decide one ticket. See Ticket page below. |
| `/memory` | Edit the factory, workspace or product document. `/memory/retro` starts a Retro. |
| `/releases` | See what is live and ready to release, write the release notes, and release the next version with one button. A release covers everything merged since the last real release; its notes are written when you press the button. Before the repository was read, it shows the last readiness check and, for an Admin, Check now. |
| `/insights` | Read time per stage and cost. Choose 7, 30 or 90 days. |
| `/settings/products/<id>` | Read Repo readiness and set gates, intake and proof for a Product. |
| `/settings/products/<id>/connect` | Connect a project: import, first look and switch on. |
| `/runs/<id>` | Old link to a run: it redirects to its ticket on the stage of the run. |
| `/settings/...` | Profile, API keys, General, Products, Connections, Models and budget, People, Health, Audit. |

## Factory view

Six fixed stages: Intake, Brief, Build, Verify, Ship, Done. A busy stage is a tinted column with its count; an empty one is a chip above the board and becomes a drop column while you drag. Cards never leave their stage.

- **Filter**: a popover; active filters are removable chips.
- **Holding up work**: one line per cause stopping several tickets.
- **Running**: a thin bar and "step N of M" from the Brief plan. **Stale** (10 minutes silent): dashed card with Restart, which queues the run again. **Back from**: the stage a ticket was sent back from.
- **Order**: drag a card, press `Alt` and an arrow key, or use the card menu.
- **Someday**: the label `bauherr:someday` parks an issue; the view links to the parked ones.

## Inbox

A list of what waits on you: ticket number, title, what waits (Brief, Result, Question or Failed), Product and age. A row opens the ticket on the tab that waits. See [Deciding in the Inbox](inbox.md).

## Ticket page

The header stays in view: title, a line about the working run, the stepper, forge links, Stop run and Drop ticket. The stepper (Intake, Brief, Build, Verify, Ship) is the navigation: a reached step is a link (`?stage=`), a later one is not, and "Waits on you" sits on the step. The ticket opens on the stage that waits on you, else on its current stage; a finished one opens on Ship.

- **Brief** and **Verify**: the document, the factory chat, and the stage's runs folded under the document.
  - From 1100 px the chat is a sticky column beside the document, with its own scroll and the composer at its foot. Sending never moves the window. Below that it sits under the document.
  - The chat is chronological: your message lands last and the reply follows without a reload. A card stays where it was asked; while open, "Open: the ask" above the composer jumps to it.
- **Build**: the run timeline with Steer this run, a comment to the working agent. Beside it: the plan as "N of M", criteria, constraints, decision log and run facts.
- **Intake** and **Ship**: the facts of the stage and its runs.
- Under every stage: the ticket history and, for an archived ticket, Restore.
- **Stop run** keeps the ticket in its stage: Retry, Back to Brief or Discard.

### The three cards

Each card has the ask, the reason, options and a free comment. The factory acts on the option you choose, not on the comment text.

- **Brief**: the factory asks one question at a time and refines the Brief after each answer. Then you approve or send it back.
- **Result**: Accept or Send back with a note. It shows before and after, criteria with proof and what was not verified.
- **Question**: what the factory cannot settle, for example failed runs, used-up verify rounds, a silent reporter or a deploy that did not finish. The options are in the card.

### Other actions

- **Back to Brief** returns a ticket in Build or Verify to Brief with a note.
- A ticket that others are **part of** is an epic. Its Result card waits until every part is Done or closed.
- **Drop ticket** ends a ticket before Ship: Archive (**Restore** reverses it) or Discard. Both close the issue as not planned.
- A note given with a decision is kept.

## Connect a project

An existing project comes in four steps. The page shows where you are.

1. **Connect**: attach a repository to the Product.
2. **Import**: all issues with comments and all open pull requests are mirrored. Nothing is written to the forge.
3. **First look**: Intake runs on every open issue and a repository check runs. The Product is `observing` and the forge writer refuses.
4. **Switch on**: the Product becomes `active`. Briefs for old issues come one at a time, at most five waiting on you.

You decide what is built: every issue that existed before connecting gets a Brief card. An open pull request that closes an issue and comes from a trusted author enters at Verify.

## Repo readiness

The Product page lists what the repository lacks: required checks, CI runs, risk areas, `AGENTS.md`, issue forms, connected sessions and branch protection. Each row says ready, gap or unknown. A gap offers a fix: set a value, open a ticket or follow a link. GitLab cannot report required checks, so that row shows unknown.

## Agent sessions

A Product's executor is `session` or `runner`. For `session`, create an agent key under API keys and add the MCP server to Claude Code. The session connects as a role and pulls runs. With a capacity of 1 to 4 it holds that many runs, one subagent each. API keys lists each session with its live runs.

## Memory

`/memory` edits one document at a time in a markdown editor with preview. Pick factory, workspace or a Product. Headings are fixed: All stages, Brief, Build, Review and Verify. A Product's side column lists its repository instruction files and the document's versions. A run page lists the memory it was given.

**Retro** starts a conversation for one Product over a range of tickets. It proposes document changes or new tickets. You apply or drop each one.

## Conversations

Conversations use assistant-ui: Thread, Composer, attachments, option lists and cards share one set of parts in `assistant-ui/`. Files: 10 MB at most.

## Settings

Settings are grouped by scope: Account holds Profile and API keys. Workspace holds General, Products, People and, for an Admin, Connections and Models and budget. Admin holds Health and Audit. Only an Admin edits Product settings. Members read them.

## Not in the UI, by design

- `/api/health`: a probe for monitoring. The same facts are in Settings, Health.
- Payload `/admin`: a developer escape hatch behind `BAUHERR_ENABLE_ADMIN=1`.
- CLI commands, environment flags and background jobs: deployment configuration.
