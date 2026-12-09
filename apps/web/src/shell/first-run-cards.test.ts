import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_OVERVIEW, AGENT_SIGNING_IN } from "../gallery/settings-fixtures.ts";
import type { AgentOverview } from "../settings-api.ts";
import { ceoRunners, folderProject, isCeoRunning, setupAgents } from "./first-run-cards.ts";

test("the agents card lists installed agents first, then the ones on offer, each in the registry's order", () => {
  assert.deepEqual(setupAgents(AGENT_OVERVIEW), [
    { id: "claude-code", name: "Claude Code", harness: "claude-code", status: "signed-in" },
    { id: "codex", name: "Codex", harness: "codex", status: "signed-in" },
    { id: "gemini", name: "Gemini CLI", harness: "gemini", status: "found" },
    { id: "opencode", name: "OpenCode", harness: "opencode", status: "missing" },
    { id: "goose", name: "Goose", harness: "goose", status: "unavailable", reason: "no build for this platform" },
    { id: "lantern", name: "Lantern", harness: "lantern", status: "install-failed", reason: "the download stopped" },
  ]);
});

const INSTALLED_CASES = [
  { state: "ready", status: "signed-in" },
  { state: "needs_sign_in", status: "found" },
  { state: "installed", status: "installed" },
  { state: "failed", status: "failed" },
] as const;

for (const { state, status } of INSTALLED_CASES) {
  test(`an installed agent the engine reports as ${state} is shown as ${status}`, () => {
    const [row] = setupAgents({ agents: [{ id: "a", name: "A", version: "1", state, reason: null, sign_in: null }], available: [] });
    assert.equal(row.status, status);
  });
}

test("an agent whose login terminal is open is shown signing in, not as one to sign in again", () => {
  const [row] = setupAgents({ agents: [AGENT_SIGNING_IN], available: [] });
  assert.equal(row.status, "signing-in");
});

test("a failure carries the engine's own words, and a blank failure carries none", () => {
  const rows = setupAgents({
    agents: [
      { id: "a", name: "A", version: "1", state: "failed", reason: { message: "no reply to its probe" }, sign_in: null },
      { id: "b", name: "B", version: "1", state: "failed", reason: { message: "  " }, sign_in: null },
    ],
    available: [],
  });
  assert.equal(rows[0].reason, "no reply to its probe");
  assert.equal(rows[1].reason, undefined);
});

test("an empty report is an empty card", () => {
  assert.deepEqual(setupAgents({ agents: [], available: [] }), []);
});

const FOLDERS: readonly [string, string][] = [
  ["/home/dana/code/atlas", "atlas"],
  ["/home/dana/code/shop-api/", "shop-api"],
  ["C:\\code\\notes site", "notes site"],
  ["  /srv/app  ", "app"],
];

for (const [path, name] of FOLDERS) {
  test(`a folder at ${JSON.stringify(path)} is named ${name}`, () => {
    assert.deepEqual(folderProject(path), { name, cwd: path.trim() });
  });
}

for (const path of ["", "   ", "/", "relative/atlas"]) {
  test(`${JSON.stringify(path)} is not a folder that can be added`, () => {
    assert.equal(folderProject(path), null);
  });
}

test("the CEO is offered only the agents the engine reports as ready", () => {
  const overview: AgentOverview = {
    agents: [
      { id: "claude-acp", name: "Claude Code", version: "1", state: "ready", reason: null, sign_in: null },
      { id: "codex-acp", name: "Codex", version: "1", state: "needs_sign_in", reason: null, sign_in: null },
      { id: "pi-acp", name: "Pi", version: "1", state: "installed", reason: null, sign_in: null },
      { id: "quill", name: "Quill", version: "1", state: "failed", reason: { message: "no reply" }, sign_in: null },
      { id: "opencode", name: "OpenCode", version: "1", state: "ready", reason: null, sign_in: null },
    ],
    available: [{ id: "goose", name: "Goose", version: "1", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
  };
  assert.deepEqual(ceoRunners(overview), [
    { id: "claude-acp", name: "Claude Code", harness: "claude-acp" },
    { id: "opencode", name: "OpenCode", harness: "opencode" },
  ]);
});

const turn = { id: "ceo-startup-v1", session_id: "s", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
const RUNNING_CASES = [
  { name: "no CEO recorded", ceo: null, chat: undefined, isRunning: false },
  { name: "a CEO recorded whose conversation has not started", ceo: { project_id: "atlas", chat_id: "ceo" }, chat: { id: "ceo", turns: [] }, isRunning: false },
  { name: "a CEO whose conversation has a turn", ceo: { project_id: "atlas", chat_id: "ceo" }, chat: { id: "ceo", turns: [turn] }, isRunning: true },
] as const;

for (const { name, ceo, chat, isRunning } of RUNNING_CASES) {
  test(`with ${name} the CEO is ${isRunning ? "" : "not "}running`, () => {
    assert.equal(isCeoRunning(ceo, chat), isRunning);
  });
}
