import test from "node:test";
import assert from "node:assert/strict";
import { isSettingsSection, persistSettingsSection, readSettingsSection, SECTIONS, settingRow, SETTINGS_GROUPS, settingsSection, type SettingsSectionId } from "./settings-sections.ts";

function preference() {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value) };
}

test("Settings groups its sections as the design lists them", () => {
  assert.deepEqual(
    SETTINGS_GROUPS.map((group) => [group.title, group.sections.map((section) => section.label)]),
    [
      ["Preferences", ["General", "Alerts"]],
      ["Agents", ["Agents", "CEO", "Keys", "Decision model"]],
      ["Projects", ["Variables", "Connectors", "Playbooks"]],
      ["This computer", ["Phone", "Storage", "Diagnostics", "About"]],
    ],
  );
});

test("every section and setting is listed once", () => {
  const ids = [...SECTIONS.map((section) => section.id), ...SECTIONS.flatMap((section) => section.settings.map((setting) => setting.target))];
  assert.deepEqual(ids, [...new Set(ids)]);
});

test("a setting row reads its name and its one line from the list", () => {
  assert.deepEqual(settingRow("theme"), { id: "theme", name: "Theme", line: "The colors the app is drawn in" });
});

test("every setting row says what it does in a few words with no full stop", () => {
  const lines = SECTIONS.flatMap((section) => section.settings.flatMap((setting) => ("line" in setting && setting.line ? [setting.line] : [])));
  assert.equal(lines.length, 13);
  for (const line of lines) {
    assert.ok(line.split(" ").length <= 9, line);
    assert.ok(!line.endsWith("."), line);
  }
});

const REMEMBERED: readonly (SettingsSectionId | null)[] = ["general", "decision-model", "about", null];
for (const section of REMEMBERED) {
  test(`leaving Settings at ${section ?? "the list"} is where it opens next`, () => {
    const storage = preference();
    persistSettingsSection("keys", storage);
    persistSettingsSection(section, storage);
    assert.equal(readSettingsSection(storage), section);
  });
}

for (const stored of [null, "", "accounts", "__proto__"]) {
  test(`a stored section of ${JSON.stringify(stored)} opens the list`, () => {
    assert.equal(readSettingsSection({ getItem: () => stored }), null);
  });
}

test("only a listed id is a section", () => {
  assert.equal(isSettingsSection("phone"), true);
  assert.equal(isSettingsSection("toString"), false);
  assert.equal(settingsSection("phone").label, "Phone");
});
