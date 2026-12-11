import test from "node:test";
import assert from "node:assert/strict";
import type { CrewMember } from "./crew-model.ts";
import { FILE_RESULT_COUNT, fileResults, isFileSearch, launcherResults, SUGGESTION_COUNT, type LauncherResult } from "./launcher-search.ts";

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
const TOOL_TITLES = { settings: "Settings", usage: "Usage", help: "Help", quests: "Quests", files: "Files", git: "Git", "away-report": "Away report" } as const;
const titleOf = (result: LauncherResult) => (result.kind === "goblin" ? result.member.title : result.kind === "file" ? result.file.path : TOOL_TITLES[result.kind]);
const titles = (query: string) => launcherResults(query, CREW, EVERYONE).map(titleOf);

test("with no search the launcher suggests a few goblins from active work", () => {
  assert.deepEqual(titles(""), CREW.slice(0, SUGGESTION_COUNT).map((item) => item.title));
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
  ["classic", ["Settings"]],
  ["agents", ["Settings"]],
  ["usage", ["Usage"]],
  ["context", ["Usage"]],
  ["help", ["Help"]],
  ["keys", ["Settings", "Help"]],
  ["quest", ["Quests"]],
  ["checks", ["Quests"]],
  ["rules", ["Quests"]],
  ["files", ["Files"]],
  ["folders", ["Files"]],
  ["git", ["Git"]],
  ["diff", ["Git"]],
  ["commit", ["Git"]],
  ["history", ["Git"]],
  ["issues", ["Git"]],
  ["pull", ["Git"]],
  ["zzz", []],
];

for (const [query, expected] of SEARCH_CASES) {
  test(`searching ${JSON.stringify(query)} finds ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(titles(query), expected);
  });
}

const LISTS = [
  { projectId: "atlas", projectName: "Atlas", paths: ["README.md", "src/main.rs", "src/auth/session.rs", "docs/main-flow.png"] },
  { projectId: "studio", projectName: "Studio", paths: ["main.go", "README.md"] },
];

test("a file search ranks files whose names start with the words first, across projects", () => {
  assert.deepEqual(
    fileResults("main", LISTS).map((result) => `${result.projectName}:${result.path}`),
    ["Studio:main.go", "Atlas:src/main.rs", "Atlas:docs/main-flow.png"],
  );
});

test("a search lists goblins, then files, then quests and settings", () => {
  const crew = [member("Notes cleanup", { goblinName: "Rollo" })];
  const files = fileResults("rules", [{ projectId: "atlas", projectName: "Atlas", paths: ["docs/rules.md"] }]);
  const everyone = [...crew, member("House rules", { goblinName: "Wren" })];
  assert.deepEqual(launcherResults("rules", crew, everyone, files).map(titleOf), ["House rules", "docs/rules.md", "Quests"]);
});

test("a file search shows a few files at most", () => {
  const many = [{ projectId: "atlas", projectName: "Atlas", paths: Array.from({ length: 20 }, (_, index) => `notes/note-${index}.md`) }];
  assert.equal(fileResults("note", many).length, FILE_RESULT_COUNT);
});

const FILE_SEARCH_CASES: readonly (readonly [string, boolean])[] = [
  ["", false],
  [" m ", false],
  ["ma", true],
  ["  readme ", true],
];

for (const [query, expected] of FILE_SEARCH_CASES) {
  test(`${JSON.stringify(query)} ${expected ? "searches" : "does not search"} files`, () => {
    assert.equal(isFileSearch(query), expected);
    if (!expected) assert.deepEqual(fileResults(query, LISTS), []);
  });
}

for (const query of ["away", "Report", "decided"]) {
  test(`searching ${JSON.stringify(query)} finds the last away report once one is saved, and never before`, () => {
    assert.ok(launcherResults(query, CREW, EVERYONE, [], true).map(titleOf).includes("Away report"));
    assert.ok(!launcherResults(query, CREW, EVERYONE, [], false).map(titleOf).includes("Away report"));
  });
}

test("a quest with no goblin yet has no session to open, so it is never listed", () => {
  const waiting = member("Queued quest", { chatId: null });
  assert.deepEqual(launcherResults("", [waiting], [waiting]), []);
  assert.deepEqual(launcherResults("queued", [waiting], [waiting]), []);
});

const SETTINGS_PLACES: readonly (readonly [string, string | null])[] = [
  ["sett", null],
  ["theme", "general"],
  ["agents", "agents"],
  ["keys", "keys"],
  ["phone", "phone"],
  ["storage", "storage"],
  ["classic", "about"],
];
for (const [query, section] of SETTINGS_PLACES) {
  test(`searching ${JSON.stringify(query)} opens Settings at ${section ?? "where it was left"}`, () => {
    const settings = launcherResults(query, CREW, EVERYONE).filter((result) => result.kind === "settings");
    assert.deepEqual(settings, [{ kind: "settings", section }]);
  });
}
