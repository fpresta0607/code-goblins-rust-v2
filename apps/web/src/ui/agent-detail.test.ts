import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_SIGNING_IN, AGENTS_EVERY_STATE, REGISTRY } from "../gallery/settings-fixtures.ts";
import type { InstalledAgent } from "../settings-api.ts";
import { agentAction, agentDetail, agentStateWord, availableAgents } from "./agent-detail.ts";

const DETAILS: readonly [string, string][] = [
  ["claude-code", "2.1.228, plan, ready"],
  ["gemini", "0.9.1, waiting"],
  ["pi", "1.4.0, per use, ready"],
  ["lantern", "0.4.1, installed"],
  ["quill", "1.2.0, per use, failed, no reply to its probe"],
];
for (const [id, detail] of DETAILS) {
  test(`agentDetail reads "${detail}" for ${id}`, () => {
    const agent = AGENTS_EVERY_STATE.find((candidate) => candidate.id === id);
    assert.ok(agent);
    assert.equal(agentDetail(agent), detail);
  });
}

test("a failure with no words adds nothing after failed", () => {
  assert.equal(agentDetail({ id: "a", name: "A", version: "1", state: "failed", reason: { message: " " }, sign_in: null }), "1, failed");
});

test("an agent whose login terminal is open says it is signing in and offers no second sign-in", () => {
  assert.equal(agentDetail(AGENT_SIGNING_IN), "0.9.1, signing in");
  assert.equal(agentAction(AGENT_SIGNING_IN, true), null);
});

test("every agent state is named in one word", () => {
  for (const agent of AGENTS_EVERY_STATE) assert.match(agentStateWord(agent.state), /^[a-z]+$/);
});

const ACTIONS: readonly { state: InstalledAgent["state"]; hasUpdate: boolean; action: string | null }[] = [
  { state: "ready", hasUpdate: false, action: null },
  { state: "ready", hasUpdate: true, action: "update" },
  { state: "needs_sign_in", hasUpdate: false, action: "sign-in" },
  { state: "needs_sign_in", hasUpdate: true, action: "sign-in" },
  { state: "installed", hasUpdate: true, action: null },
  { state: "failed", hasUpdate: true, action: "update" },
  { state: "failed", hasUpdate: false, action: null },
];
for (const { state, hasUpdate, action } of ACTIONS) {
  test(`a ${state} agent ${hasUpdate ? "with" : "without"} an update offers ${action ?? "no action"}`, () => {
    assert.equal(agentAction({ id: "a", name: "A", version: "1", state, reason: null, sign_in: null }, hasUpdate), action);
  });
}

test("availableAgents lists registry agents that are not installed, by name", () => {
  const installed = AGENTS_EVERY_STATE.filter((agent) => agent.id !== "lantern" && agent.id !== "quill");
  assert.deepEqual(availableAgents(REGISTRY, installed).map((agent) => agent.name), ["Lantern", "Quill"]);
  assert.deepEqual(availableAgents(REGISTRY, AGENTS_EVERY_STATE), []);
});
