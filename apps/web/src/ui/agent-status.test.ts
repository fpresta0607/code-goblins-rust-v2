import test from "node:test";
import assert from "node:assert/strict";
import { agentActionLabel, agentStatusText, type AgentStatus } from "./agent-status.ts";

const CASES: readonly { status: AgentStatus; text: string; action: string | null }[] = [
  { status: "signed-in", text: "found on this computer", action: null },
  { status: "found", text: "found, not signed in", action: "Sign in" },
  { status: "missing", text: "not installed", action: "Install" },
];

for (const { status, text, action } of CASES) {
  test(`agent status ${status} reads "${text}" with action ${action ?? "none"}`, () => {
    assert.equal(agentStatusText(status), text);
    assert.equal(agentActionLabel(status), action);
  });
}
