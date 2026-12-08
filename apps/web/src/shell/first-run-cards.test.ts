import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_OVERVIEW } from "../gallery/settings-fixtures.ts";
import { folderProject, setupAgents } from "./first-run-cards.ts";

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
    const [row] = setupAgents({ agents: [{ id: "a", name: "A", version: "1", state, reason: null }], available: [] });
    assert.equal(row.status, status);
  });
}

test("a failure carries the engine's own words, and a blank failure carries none", () => {
  const rows = setupAgents({
    agents: [
      { id: "a", name: "A", version: "1", state: "failed", reason: { message: "no reply to its probe" } },
      { id: "b", name: "B", version: "1", state: "failed", reason: { message: "  " } },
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
