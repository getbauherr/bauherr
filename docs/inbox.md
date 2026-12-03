# Deciding in the Inbox

The Inbox at `/inbox` lists what waits for you. Decisions are made on the ticket page, in the chat next to the document.

## The list

One row per ticket that waits on you: number, title, what waits (Brief, Result, Question, Failed or Session), Product and age. Nothing else is listed: no working tickets, no decided ones. A row opens the ticket on the stage that waits.

A Session row is a ticket whose run is queued while no session of that role is connected. The Product's executor must be Session. The Runner executor never shows it.

The row says why. For example: "No reviewer session is connected." It names the work that has not started and how long it waited. The call to action sits in a bar above the whole app, on every page except Requests, one line per missing role. Its button "Copy prompt for reviewer" copies the prompt that tells a Claude Code session to connect as that role and work the queue. A quiet link "First time? Set up the connection" opens Settings, Agent key.

The ticket's status chip reads "No reviewer connected". Session rows come after the decisions. A row leaves the Inbox when a session of the role connects.

`j` and `k` move, `Enter` opens, `/` writes to the factory on a ticket page. The badge on the sidebar counts the rows. Long lists load fifty rows at a time.

## One decision

A ticket opens on the stage that waits on you, tagged "Waits on you" on its step. The chat on the right shows what you decided before and the pending decision as a card: the question, one reason, the Recommended option preselected, the other options and Your own answer. Every `#ref` links to its ticket.

- **Answer**: sends the chosen option. The recommended one is preselected.
- **Undo, not confirmation**: pressing Answer shows a receipt and a toast with Undo for six seconds. The decision is written when the toast runs out or when you leave the ticket. Undo writes nothing.
- **Your own answer**: on a final card (approve the Brief, accept the Result) it goes to the factory as your message through the steering turn and decides nothing. The card stays open.

## A Brief with questions

The Brief stage shows the Brief as a document on the left and the factory chat on the right. The Brief reads Goal, Mockups, Flow, Criteria, Plan, Risk, Out of scope and, folded, Shape. The header stays in view.

- **One question at a time**: each question names the Brief part it is About as a chip and says why it matters. The counter names the open topics. The chip scrolls the document to that part and highlights it; so does a new question when it arrives.
- **Options**: the recommended one is preselected, and the last row is Your own answer. The quiet link Approve as it is approves the Brief with the recommended answers.
- **Answer**: stores your answer at once and the factory reacts to it. A reply line says what changed, the Brief on the left is updated, and the next question follows. The document marks what the latest answer changed or added, and strikes through what it removed, for that turn only.
- **A failed turn** keeps your answer. The chat says the factory could not refine the Brief and offers Retry; the other questions go on meanwhile.
- **No model connected**: the chat says so once at the top ("The factory cannot talk right now: no model is connected"), lists your answers and offers Retry. The per-answer cards collapse into that notice.
- **A question as your own answer**, when it ends with "?", is answered by the refinement turn in its reply before the next question. If the turn fails, the notice marks it as not answered yet and the Send back note carries it.
- **A big change**: when an answer changes the ticket fundamentally, the factory writes the Brief again.
- **When nothing is open** the chat says "Nothing open. Since the first draft: ..." and lists the changes. It offers Approve Brief (recommended), Send back and Your own answer. Approving has the same six seconds of Undo.
- **Approve** is recommended only when every answer reached the Brief. If a turn failed and no retry worked, the card says that the factory could not work in N of your answers. It recommends Send back and offers Retry. The Send back note is pre-filled with those answers and open questions. Approve stays available, not recommended.
- **Mockups** are thumbnails of equal height, side by side. A click opens the picture in a modal with previous and next; Esc closes it. An HTML mockup runs in a frame without scripts and without network access. Click a part of it in the modal and write a comment: it goes to the factory as your message, marked "Mockup, pin N", and the factory may answer with a new version of the mockup. A Connection's setting "Writes visual mockups" (default Yes) switches that off.
- On a phone the chat sits below the Brief and a bar jumps to the open question.

## Dropping a ticket

Drop ticket sits in the header of every stage while the ticket is open and before Ship. It offers Archive, which is recommended and can be restored from the ticket history under the stage, or Discard, which closes the issue as not planned. An optional reason is kept on the ticket. You do not have to answer the Brief's questions first.

## A Result

The Verify stage shows the Result as a document on the left and the factory chat on the right: the summary, each criterion on one line, before and after pictures as thumbnails of equal height (a click opens them in the same modal), what was not verified. A question or reply names the criterion it is about as a chip that scrolls to it and opens it. A criterion opens to its proof; Not met criteria and the criterion a question is about start open. Output proof is a terminal panel cut to its last eight lines with Show all.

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
