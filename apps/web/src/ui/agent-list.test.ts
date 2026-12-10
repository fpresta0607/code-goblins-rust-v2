import test from "node:test";
import assert from "node:assert/strict";
import { ACCOUNTS, AGENTS, AVAILABLE_AGENTS } from "../gallery/settings-fixtures.ts";
import type { AvailableAgent, InstalledAgent } from "../settings-api.ts";
import { agentList } from "./agent-list.ts";

const installed = (id: string): InstalledAgent => ({ id, name: id, version: "1", state: "ready", reason: null, sign_in: null });
const offered = (id: string, parts: Partial<AvailableAgent> = {}): AvailableAgent => ({ id, name: id, version: "1", state: "not_installed", installable: true, unavailable_reason: null, reason: null, ...parts });
const ids = (agents: readonly { id: string }[]) => agents.map((agent) => agent.id);

test("Claude Code, Codex and Pi come first, whether installed or not, then the others on the computer", () => {
  const list = agentList({ agents: [installed("gemini"), installed("pi-acp"), installed("goose")], available: [offered("codex-acp"), offered("claude-acp")] }, []);
  assert.deepEqual(ids(list.agents), ["claude-acp", "codex-acp", "pi-acp", "gemini", "goose"]);
  assert.deepEqual(list.agents.map((agent) => agent.available !== undefined), [true, true, false, false, false]);
});

test("More agents holds the rest by name and leaves out what cannot be installed here", () => {
  const list = agentList({ agents: [], available: [...AVAILABLE_AGENTS, offered("amp")] }, []);
  assert.deepEqual(ids(list.more), ["amp", "lantern", "opencode"]);
});

test("a main agent that cannot be installed here is not offered", () => {
  const list = agentList({ agents: [], available: [offered("pi-acp", { installable: false, unavailable_reason: "no build" })] }, []);
  assert.deepEqual([ids(list.agents), ids(list.more)], [[], []]);
});

test("each account sits beneath its agent, and an account of an unlisted agent is kept", () => {
  const list = agentList({ agents: [...AGENTS], available: [] }, ACCOUNTS);
  const beneath = Object.fromEntries(list.agents.map((agent) => [agent.id, agent.accounts.map((account) => account.id)]));
  assert.deepEqual(beneath["claude-code"], ["anthropic-dana", "anthropic-team"]);
  assert.deepEqual(list.otherAccounts, []);
  assert.deepEqual(ids(agentList({ agents: [], available: [] }, ACCOUNTS).otherAccounts), ids(ACCOUNTS));
});
