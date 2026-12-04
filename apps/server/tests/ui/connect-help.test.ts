import { isValidElement, type ReactElement } from "react";
import { describe, expect, it } from "bun:test";
import { ConnectHelp } from "../../src/app/(app)/components/connect/ConnectHelp";
import {
  connectPrompt,
  SESSION_ROLES,
} from "../../src/app/(app)/lib/connect-prompt";

const copyOf = (role: string): { text: string; label: string } => {
  const tree = ConnectHelp({ role });
  const children = (tree.props as { children: unknown[] }).children;
  const button = children.find(
    (child): child is ReactElement<{ text: string; label: string }> =>
      isValidElement(child),
  );
  if (!button) throw new Error("No copy button");
  return button.props;
};

describe("the prompt to connect a session", () => {
  it.each(SESSION_ROLES)("copies the ready prompt for %s", (role) => {
    expect(connectPrompt(role)).toBe(
      `Connect to bauherr as ${role} and work the queue.`,
    );
    expect<unknown>(copyOf(role)).toEqual({
      text: connectPrompt(role),
      label: `Copy prompt for ${role}`,
      size: "sm",
    });
  });
});
