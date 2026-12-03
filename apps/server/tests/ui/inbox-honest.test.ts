import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, describe, expect, it, mock } from "bun:test";
import { DecisionCard } from "../../src/app/(app)/components/inbox/DecisionCard";
import type { Pending } from "../../src/app/(app)/components/inbox/use-pending-decisions";
import { decisionOf } from "../../src/app/(app)/lib/inbox-decision";
import {
  DOWN_TOOL,
  FAILED_TOOL,
  threadOf,
} from "../../src/app/(app)/lib/inbox-thread";
import type { RefinementView } from "../../src/core/refine/view";
import { emptyRecord, type Decision } from "../../src/core/record/schema";
import {
  cardOf,
  need,
  refsOf,
  source,
  sourceOf,
} from "../helpers/ticket-source";

void mock.module("../../src/app/(app)/(shell)/tickets/refine-actions", () => ({
  answerBriefQuestion: mock(),
  commentOnMockup: mock(),
  retryRefinement: mock(),
}));

afterEach(cleanup);

const brief = cardOf("brief", "one-way-door", [], 2);

const asked = (id: string, question: string): Decision => ({
  id,
  question,
  options: [
    { id: "a", label: "Yes" },
    { id: "b", label: "No" },
  ],
  recommended: "a",
  answer: "own",
  text: "x",
  by: "owner",
});

const decisions = [asked("d1", "Ship at once?"), asked("d2", "Which step?")];
const record = { ...emptyRecord(source, "change"), decisions };

const failedTurn = (
  id: number,
  text: string,
  decisionId: string,
  unreachable: boolean,
) => ({
  id,
  at: `2026-12-03T10:0${id}:00Z`,
  from: { kind: "own" as const, text, decisionId },
  reason: "The model gateway is not set up",
  unreachable,
});

const turn = (changes: string[]) => ({
  id: 20,
  at: "2026-12-03T10:30:00Z",
  owner: { text: "Yes", ref: null },
  reply: "Noted.",
  refs: [],
  status: "done" as const,
  changes,
});

const view = (refinement: Partial<RefinementView>) => ({
  record,
  refinement: {
    turns: [],
    failed: [],
    topics: null,
    marks: [],
    changes: [],
    pins: [],
    ...refinement,
  },
});

const primaries = (extra: Partial<RefinementView>) =>
  need(decisionOf(sourceOf(brief, view(extra))))
    .options.filter((o) => o.tier === "primary")
    .map((o) => o.choice);

describe("the final Brief card recommends Approve only when the factory refined with every answer", () => {
  it("recommends Approve after a successful turn with nothing open", () => {
    const model = need(
      decisionOf(
        sourceOf(
          brief,
          view({ turns: [turn(["Changed: C1"])], changes: ["Changed: C1"] }),
        ),
      ),
    );
    expect(
      model.options.filter((o) => o.tier === "primary").map((o) => o.choice),
    ).toEqual(["approve"]);
    expect(model.headline).toBe(
      "Nothing open. Since the first draft: 1 changed.",
    );
    expect(model.missing).toBeNull();
  });

  it("recommends Send back and names what is missing when a turn failed", () => {
    const failed = [
      failedTurn(1, "What is the executor step?", "d1", true),
      failedTurn(2, "Yes", "d2", true),
    ];
    const model = need(decisionOf(sourceOf(brief, view({ failed }))));
    expect(
      model.options.filter((o) => o.tier === "primary").map((o) => o.choice),
    ).toEqual(["request-changes"]);
    expect(model.options.find((o) => o.choice === "approve")?.tier).toBe(
      "secondary",
    );
    expect(model.headline).toBe(
      "The factory could not work in 2 of your answers, so the Brief does not reflect them yet.",
    );
    expect(model.missing?.retryIds).toEqual([1, 2]);
    expect(model.missing?.sendBackNote).toContain(
      "- You asked, not answered yet: What is the executor step?",
    );
    expect(model.missing?.sendBackNote).toContain(
      "- Which step? Your answer: Yes",
    );
  });

  it("is back to Approve once the failed answer was retried successfully", () => {
    expect(primaries({ failed: [], turns: [turn([])] })).toEqual(["approve"]);
  });

  it("prefills the Send back note and offers Retry", () => {
    const failed = [failedTurn(1, "What is the executor step?", "d1", false)];
    const model = need(decisionOf(sourceOf(brief, view({ failed }))));
    const stage = mock<Pending["stage"]>();
    const pending: Pending = { staged: {}, stage, undo: mock(), flush: mock() };
    render(createElement(DecisionCard, { model, pending }));
    expect(
      screen
        .getByRole("radio", { name: /Request changes \(Recommended\)/ })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toContain(
      "What is the executor step?",
    );
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    expect(document.activeElement).not.toBe(screen.getByRole("textbox"));
    fireEvent.click(screen.getByRole("button", { name: "Answer" }));
    const staged = stage.mock.calls[0]?.[0];
    expect(staged?.input).toMatchObject({ choice: "request-changes" });
    expect(staged?.input.note).toContain("What is the executor step?");
  });
});

describe("the gateway is down", () => {
  const tools = (failed: ReturnType<typeof failedTurn>[]) =>
    threadOf(
      sourceOf(null, view({ failed })),
      refsOf(),
      [],
      "brief",
    ).messages.flatMap((message) =>
      typeof message.content === "string"
        ? []
        : message.content.flatMap((part) =>
            part.type === "tool-call" ? [part] : [],
          ),
    );

  it("says it once, first, and lists every answer in it", () => {
    const failed = [1, 2, 3].map((n) =>
      failedTurn(n, n === 1 ? "Why?" : `Answer ${n}`, "d1", true),
    );
    const calls = tools(failed);
    expect(calls.filter((call) => call.toolName === DOWN_TOOL)).toHaveLength(1);
    expect(calls.filter((call) => call.toolName === FAILED_TOOL)).toHaveLength(
      0,
    );
    expect(calls[0]).toMatchObject({
      toolName: DOWN_TOOL,
      args: {
        retryIds: [1, 2, 3],
        answers: [
          { text: "Why?", question: true },
          { question: false },
          { question: false },
        ],
      },
    });
  });

  it("keeps a per-answer card for a failure that is not a missing model", () => {
    const calls = tools([
      failedTurn(1, "Yes", "d1", true),
      failedTurn(2, "No", "d2", false),
    ]);
    expect(calls.map((call) => call.toolName)).toEqual([
      DOWN_TOOL,
      FAILED_TOOL,
    ]);
  });
});
