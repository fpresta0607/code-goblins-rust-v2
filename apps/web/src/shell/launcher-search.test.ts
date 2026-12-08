import test from "node:test";
import assert from "node:assert/strict";
import type { CrewMember } from "./crew-model.ts";
import { launcherResults, SUGGESTION_COUNT } from "./launcher-search.ts";

const member = (title: string, parts: Partial<CrewMember> = {}): CrewMember => ({
  id: `goblin:${title}`,
  chatId: title,
  questId: null,
  persona: "general",
  state: "idle",
  title,
  goblinName: null,
  roleName: "Goblin",
  repository: null,
  harness: null,
  ...parts,
});

const CREW = ["Login tests", "Checkout review", "Export speed", "Deploy script"].map((title) => member(title));
const EVERYONE = [...CREW, member("Old cleanup", { goblinName: "Rollo", roleName: "Builder", repository: "Atlas", harness: "codex" })];
const TOOL_TITLES = { settings: "Settings", usage: "Usage", help: "Help", quests: "Quests" } as const;
const titles = (query: string, isListingAll = false) => launcherResults(query, CREW, EVERYONE, isListingAll).map((result) => (result.kind === "goblin" ? result.member.title : TOOL_TITLES[result.kind]));

test("with no search the launcher suggests a few goblins from active work", () => {
  assert.deepEqual(titles(""), CREW.slice(0, SUGGESTION_COUNT).map((item) => item.title));
});

test("the Goblin tool lists every goblin", () => {
  assert.deepEqual(titles("", true), EVERYONE.map((item) => item.title));
});

const SEARCH_CASES: readonly (readonly [string, readonly string[]])[] = [
  ["login", ["Login tests"]],
  ["  CHECKOUT ", ["Checkout review"]],
  ["builder", ["Old cleanup"]],
  ["rollo", ["Old cleanup"]],
  ["atlas", ["Old cleanup"]],
  ["codex", ["Old cleanup"]],
  ["sett", ["Settings"]],
  ["theme", ["Settings"]],
  ["agents", ["Settings"]],
  ["usage", ["Usage"]],
  ["context", ["Usage"]],
  ["help", ["Help"]],
  ["keys", ["Settings", "Help"]],
  ["quest", ["Quests"]],
  ["checks", ["Quests"]],
  ["rules", ["Quests"]],
  ["zzz", []],
];

for (const [query, expected] of SEARCH_CASES) {
  test(`searching ${JSON.stringify(query)} finds ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(titles(query), expected);
  });
}

test("a quest with no goblin yet has no session to open, so it is never listed", () => {
  const waiting = member("Queued quest", { chatId: null });
  assert.deepEqual(launcherResults("", [waiting], [waiting], true), []);
  assert.deepEqual(launcherResults("queued", [waiting], [waiting], false), []);
});
