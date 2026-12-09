import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { FEATURES, featureIds, featureVisits, isFeatureId } from "./feature-map.ts";

const SOURCE_ROOT = fileURLToPath(new URL(".", import.meta.url));
const MARK_IN_SOURCE = /data-feature=(?:"([a-z-]+)"|\{`([a-z-]+)\$\{)/g;
const SIDEBAR_ENTRY = /<(?:Wordmark|NavRow|CommandCenterButton|CrewRow)\b[\s\S]*?\/>/g;
const SIDEBAR_MARK = /\sdata-feature="sidebar-[a-z-]+"/;

function sourceFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(path);
    return /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [path] : [];
  });
}

test("a feature reached at both widths is visited in both themes at each width", () => {
  const visits = featureVisits({ home: { reach: { desktop: [], phone: [] } } });
  assert.deepEqual(visits, [
    { id: "home", width: "desktop", theme: "night" },
    { id: "home", width: "desktop", theme: "light" },
    { id: "home", width: "phone", theme: "night" },
    { id: "home", width: "phone", theme: "light" },
  ]);
});

test("a feature reached only on a desktop is never visited at phone width", () => {
  const visits = featureVisits({ sidebar: { reach: { desktop: [] } }, faces: { reach: { phone: [] } } });
  assert.deepEqual(
    visits.map((visit) => `${visit.id} ${visit.width}`),
    ["sidebar desktop", "sidebar desktop", "faces phone", "faces phone"],
  );
});

test("the walk visits every feature in the map", () => {
  assert.deepEqual(new Set(featureVisits(FEATURES).map((visit) => visit.id)), new Set(featureIds()));
});

const ID_CASES: readonly (readonly [string, boolean])[] = [
  ["home", true],
  ["settings", true],
  ["question-card", true],
  ["launcher-usage", true],
  ["launcher-quests", true],
  ["first-run-agents", true],
  ["tour-away", true],
  ["help-idea-command-center", true],
  ["tour-terminal", false],
  ["", false],
  ["Home", false],
  ["launcher-terminal", true],
  ["launcher-connections", true],
  ["terminal-screen", true],
  ["connection-detail", true],
  ["launcher-browser", true],
  ["browser-control", true],
  ["launcher-git", true],
  ["launcher-files", true],
  ["git-diff", true],
  ["file-view", true],
  ["toString", false],
  ["constructor", false],
];

for (const [value, expected] of ID_CASES) {
  test(`isFeatureId(${JSON.stringify(value)}) is ${expected}`, () => {
    assert.equal(isFeatureId(value), expected);
  });
}

test("feature names are unique", () => {
  const names = featureIds().map((id) => FEATURES[id].name);
  assert.deepEqual(
    names.filter((name, index) => names.indexOf(name) !== index),
    [],
  );
});

test("every mark the map names is rendered by the source", () => {
  const found = sourceFiles(SOURCE_ROOT).flatMap((path) => [...readFileSync(path, "utf8").matchAll(MARK_IN_SOURCE)]);
  const marks = new Set(found.flatMap((match) => (match[1] ? [match[1]] : [])));
  const prefixes = found.flatMap((match) => (match[2] ? [match[2]] : []));
  const isRendered = (mark: string) => marks.has(mark) || prefixes.some((prefix) => mark.startsWith(prefix));
  assert.deepEqual(
    featureIds()
      .map((id) => FEATURES[id].mark)
      .filter((mark) => !isRendered(mark)),
    [],
  );
});

test("every entry in the crew sidebar carries its mark", () => {
  const source = readFileSync(join(SOURCE_ROOT, "shell", "crew-sidebar.tsx"), "utf8");
  const entries = [...source.matchAll(SIDEBAR_ENTRY)].map((match) => match[0]);
  assert.ok(entries.length > 0, "the sidebar renders its entries");
  assert.deepEqual(
    entries.filter((entry) => !SIDEBAR_MARK.test(entry)),
    [],
  );
});
