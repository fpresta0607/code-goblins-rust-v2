import test from "node:test";
import assert from "node:assert/strict";
import { agentActionLabel, agentStatusText, type AgentStatus } from "./agent-status.ts";

const CASES: readonly { status: AgentStatus; text: string; action: string | null }[] = [
  { status: "signed-in", text: "found on this computer", action: null },
  { status: "found", text: "found, not signed in", action: "Sign in" },
  { status: "signing-in", text: "found, signing in", action: null },
  { status: "missing", text: "not installed", action: "Install" },
  { status: "installed", text: "installed, not checked yet", action: null },
  { status: "failed", text: "failed its check", action: null },
  { status: "install-failed", text: "install failed", action: "Install" },
  { status: "unavailable", text: "not available here", action: null },
];

for (const { status, text, action } of CASES) {
  test(`agent status ${status} reads "${text}" with action ${action ?? "none"}`, () => {
    assert.equal(agentStatusText(status), text);
    assert.equal(agentActionLabel(status), action);
  });
}
