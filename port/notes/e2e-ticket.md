# e2e-ticket

The two ticket page failures of the first end-to-end run (`port/notes/e2e.md`, package 2).

## Defects fixed

- `web/src/components/inbox/use-outbox.ts`, `web/src/components/inbox/InboxThread.tsx`: after a chat turn the chat did not move, so the open card never left the chat viewport. The chat moved to a sent message only as a side effect of how long the request took (see "What the old page did on a chat turn"); `POST /api/tickets/{id}/steer` answers in 20 to 46 ms, too short for it. The chat is now busy until the thread holds the sent turn (or the send failed), and goes to the end of the thread when sending is over, which is where the old page ended (`web/tests/inbox-outbox.test.ts`; `chat-behaviour.spec.ts:66`, 6 of 6 repeats green).
- `web/e2e/ticket.spec.ts:122`: `getByText('Which storage should the export use?')` asks for the card heading now. The spec line was wrong against the old page, see below.

## What the old page rendered (ticket "Question from the agent")

Measured on the old Next.js app (dev server) against a copy of the old seeded database:

- The old page has the question in the same three places: the section "The agent asks" (`QuestionFacts.tsx#Asked`), the card heading and the card's reason line (`lib/inbox-decision.ts#headlineOf` and `#reasonOf` both return `card.text` for an agent question). `getByText` counted 1 element for the first 120 ms and 3 from 220 ms on: the section came with the page, the chat rendered after it. The old spec passed because `toBeVisible` succeeded on the first poll.
- The components and `lib/` files of the ticket page are the old ones but for imports and the router (`diff` of `components/{ticket,stage,inbox,assistant-ui}` and `lib/`), the seeded card is the same (`text`, `reason: agent`, two options), and the seed writes no extra event. Nothing to fix in the view or the seed.
- The SPA renders the three in one commit, so the strict locator failed.

## What the old page did on a chat turn

Probe: scroll position of the chat viewport every 8 ms, 1440 px.

- assistant-ui (`turnAnchor="top"` in `thread.aui.tsx`) scrolls the sent message to the top of the chat only while the thread is running, and needs about three frames before the scroll starts. When running ends it takes its reserve away again and the viewport falls to the end of the thread.
- Old app: the server action took 43 to 80 ms, the scroll started, the viewport ended at the end of the thread after every turn; after five turns the card was above the viewport.
- SPA before the fix: running ended after 20 to 46 ms, from the second turn on before the scroll was issued, and the viewport did not move. With 400 ms added to the request in the browser the unfixed SPA passed.
- SPA after the fix: the viewport ends at the end of the thread after every turn, with a fast and with a slow (1.5 s) answer.

## Old page against SPA, 46 ticket pages

Accessibility snapshots of `main` (all folds opened, 1440 px) of 21 seeded tickets, five of them on each of the five stages, from the old app and from the SPA: same number of lines on every page; the only differing lines are relative times ("3 min ago"), "Open for" durations and run ids. No other difference found on the ticket page. Not compared: styling, the 390 px layout, pages after a decision.

## Old defects seen, not changed

- At 390 px the document grows while a chat turn is running: the chat viewport does not scroll there (`overflow-visible`), so the library's reserve under the reply grows by its own height every frame (document 3 000 px to 67 000 px during a 1.5 s answer, measured on the old app and on the SPA), and is taken away when the turn is over. The window does not move, the scrollbar does. Fix would be no `turnAnchor` where the viewport does not scroll.
- An agent question shows its text three times (section, card heading, card reason).

## Scratch (not in the repository)

`SRC/.claude/port-tmp/e2e-ticket/`: `run.sh` (Playwright against the Rust server), `old.sh` (old Next.js dev server on port 3431 against a database copy, then the old Playwright; needs a copy of `port-tmp/oldsrc` next to it and the database `old_e2e-ticket` created from the template `old`), `zz-snap.spec.ts` and `zz-phone.spec.ts` (the snapshot dump and the scroll probe; copy into the `e2e` folder to run), `snap/{old,new}/` (the 46 snapshots).
