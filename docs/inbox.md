# Deciding in the Inbox

The Inbox at `/inbox` lists what waits for you. Decisions are made on the ticket page, in the chat next to the document.

## The list

One row per ticket that waits on you: number, title, what waits (Brief, Result, Question or Failed), Product and age. Nothing else is listed: no working tickets, no decided ones. A row opens the ticket on the tab that waits.

`j` and `k` move, `Enter` opens, `/` writes to the factory on a ticket page. The badge on the sidebar counts the rows. Long lists load fifty rows at a time.

## One decision

A ticket opens on the tab that waits on you, tagged "Waits on you". The chat on the right shows what you decided before and the pending decision as a card: the question, one reason, the Recommended option preselected, the other options and Your own answer. Every `#ref` links to its ticket.

- **Answer**: sends the chosen option. The recommended one is preselected.
- **Undo, not confirmation**: pressing Answer shows a receipt and a toast with Undo for six seconds. The decision is written when the toast runs out or when you leave the ticket. Undo writes nothing.
- **Your own answer**: on a final card (approve the Brief, accept the Result) it goes to the factory as your message through the steering turn and decides nothing. The card stays open.

## A Brief with questions

The Brief tab shows the Brief as a document on the left and the factory chat on the right. The Brief reads Goal, Mockups, Flow, Criteria, Plan, Risk, Out of scope and, folded, Shape.

- **One question at a time**: each question names the Brief part it is About. The link scrolls there and the part is tagged Asked in the chat.
- **Options**: the recommended one is preselected, and the last row is Your own answer.
- **Answer**: sends the chosen option or your own text. Nothing is written yet; an answered question folds to a one-line receipt and counts under Your decisions.
- **After the last answer** the chat offers Approve Brief (recommended), Send back and Your own answer. Approving writes all answers with the approval, with the same six seconds of Undo.
- On a phone the chat sits below the Brief and a bar jumps to the open question.

## A Result

The Result tab shows the Result as a document on the left and the factory chat on the right: the summary, each criterion on one line, before and after pictures, what was not verified. A criterion opens to its proof; Not met criteria and the criterion a question is about start open. Output proof is a terminal panel cut to its last eight lines with Show all.

Questions of the verifier come one at a time in the chat. The final card offers Accept (recommended), Send back and Your own answer.

## Ending a criteria loop

A ticket can bounce between Build and Verify on a criterion that cannot be met. These actions end the loop without a new Brief.

- **Drop criteria**: pick the criteria to forget and add a note. Dropped criteria show on the Result card as "Dropped by you". You cannot drop all of them.
- **Accept anyway**: accept the Result with the unmet criteria. The card shows them as "Not met, accepted by you".
- **Retry Brief**: when a Brief rewrite fails, the card says why. Retry the rewrite or discard the ticket.

Dropping after the verify rounds are used up sends the ticket back to Verify once, on the same code. If every remaining criterion is already met, it goes straight to the Result card.

## Steering by typing

The composer is always there. Type what you want, for example "Drop c3 and c4, no new Brief".

1. The factory reads the ticket and proposes one action, shown as the same receipt with Undo.
2. Nothing happens until the six seconds pass or you leave the ticket. The factory only proposes what the options already offer.
3. A question gets a plain answer and no action.
4. An action that does not fit, such as dropping every criterion, is refused in the thread.

When the model is not available, your words come back as a proposal card: "post this as a comment?". You press the button to post it.
