import test from "node:test";
import assert from "node:assert/strict";
import { agentActionLabel, agentStatusText, type AgentStatus } from "./agent-status.ts";

const CASES: readonly { status: AgentStatus; text: string; action: string | null }[] = [
  { status: "signed-in", text: "Signed in", action: null },
  { status: "found", text: "Found", action: "Sign in" },
  { status: "signing-in", text: "Signing in", action: null },
  { status: "missing", text: "Setup needed", action: "Install" },
  { status: "installing", text: "Installing", action: null },
  { status: "installed", text: "Unchecked", action: null },
  { status: "failed", text: "Check failed", action: null },
  { status: "install-failed", text: "Install failed", action: "Install" },
  { status: "unavailable", text: "Unavailable", action: null },
];

for (const { status, text, action } of CASES) {
  test(`agent status ${status} reads "${text}" with action ${action ?? "none"}`, () => {
    assert.equal(agentStatusText(status), text);
    assert.equal(agentActionLabel(status), action);
  });
}
