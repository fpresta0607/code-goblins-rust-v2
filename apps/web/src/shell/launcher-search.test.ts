import test from "node:test";
import assert from "node:assert/strict";
import type { CrewMember } from "./crew-model.ts";
import { FILE_RESULT_COUNT, fileResults, isFileSearch, launcherResults, SUGGESTION_COUNT } from "./launcher-search.ts";

const member = (title: string, parts: Partial<CrewMember> = {}): CrewMember => ({
  id: `goblin:${title}`,
  chatId: title,
  questId: null,
  persona: "general",
  state: "idle",
  title,
  roleName: "Goblin",
  repository: null,
  harness: null,
  ...parts,
});

const CREW = ["Login tests", "Checkout review", "Export speed", "Deploy script"].map((title) => member(title));
const EVERYONE = [...CREW, member("Old cleanup", { roleName: "Builder", repository: "Atlas", harness: "codex" })];
const TOOL_TITLES = { settings: "Settings", usage: "Usage", help: "Help", quests: "Quests", files: "Files", git: "Git" } as const;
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
  ["files", ["Files"]],
  ["folders", ["Files"]],
  ["git", ["Git"]],
  ["diff", ["Git"]],
  ["commit", ["Git"]],
  ["history", ["Git"]],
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

test("a quest with no goblin yet has no session to open, so it is never listed", () => {
  const waiting = member("Queued quest", { chatId: null });
  assert.deepEqual(launcherResults("", [waiting], [waiting], true), []);
  assert.deepEqual(launcherResults("queued", [waiting], [waiting], false), []);
});
