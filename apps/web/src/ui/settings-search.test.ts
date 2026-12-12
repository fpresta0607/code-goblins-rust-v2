import test from "node:test";
import assert from "node:assert/strict";
import { AGENTS, AVAILABLE_AGENTS } from "../gallery/settings-fixtures.ts";
import { agentList } from "./agent-list.ts";
import { agentEntries, searchSettings, SETTINGS_ENTRIES } from "./settings-search.ts";

const ENTRIES = [...SETTINGS_ENTRIES, ...agentEntries(agentList({ agents: [...AGENTS], available: [...AVAILABLE_AGENTS] }, []))];
const first = (query: string) => {
  const [entry] = searchSettings(query, ENTRIES);
  return entry && [entry.section, entry.target];
};

const FOUND: readonly (readonly [string, string, string | null])[] = [
  ["theme", "general", "theme"],
  ["  LIGHT ", "general", "theme"],
  ["quiet", "general", "quiet-shows"],
  ["desktop", "alerts", "notifications"],
  ["keys", "keys", null],
  ["environment", "variables", null],
  ["mcp", "connectors", null],
  ["tailscale", "phone", null],
  ["disk", "storage", null],
  ["storage limit", "storage", "storage-limit"],
  ["backup", "storage", "back-up"],
  ["uninstall", "storage", "uninstall"],
  ["daily cap", "decision-model", "decision-cap"],
  ["router", "decision-model", null],
  ["who runs", "ceo", "ceo-runner"],
  ["release notes", "about", "whats-new"],
  ["updates", "about", "version"],
  ["codex", "agents", "agent:codex"],
  ["gemini", "agents", "agent:gemini"],
  ["opencode", "agents", "agent:opencode"],
];
for (const [query, section, target] of FOUND) {
  test(`searching ${JSON.stringify(query)} leads to ${target ?? section}`, () => {
    assert.deepEqual(first(query), [section, target]);
  });
}

for (const query of ["", "   ", "zzz", "goose"]) {
  test(`searching ${JSON.stringify(query)} finds nothing`, () => {
    assert.deepEqual(searchSettings(query, ENTRIES), []);
  });
}

test("an agent behind More agents says so, and an installed one does not", () => {
  assert.equal(searchSettings("opencode", ENTRIES)[0].isInMore, true);
  assert.equal(searchSettings("codex", ENTRIES)[0].isInMore, false);
});
