import test from "node:test";
import assert from "node:assert/strict";
import { isModeShortcut, MODE_STORAGE_KEY, modeAccessibleName, nextMode, persistMode, readMode } from "./composer-mode.ts";

const NO_MODIFIERS = { shiftKey: false, ctrlKey: false, altKey: false, metaKey: false };

test("nextMode switches between Ask first and Away", () => {
  assert.equal(nextMode("ask"), "away");
  assert.equal(nextMode("away"), "ask");
});

test("isModeShortcut accepts Shift Tab alone", () => {
  assert.equal(isModeShortcut({ ...NO_MODIFIERS, key: "Tab", shiftKey: true }), true);
});

for (const [name, event] of [
  ["a plain Tab", { ...NO_MODIFIERS, key: "Tab" }],
  ["Shift with another key", { ...NO_MODIFIERS, key: "A", shiftKey: true }],
  ["Ctrl Shift Tab", { ...NO_MODIFIERS, key: "Tab", shiftKey: true, ctrlKey: true }],
  ["Alt Shift Tab", { ...NO_MODIFIERS, key: "Tab", shiftKey: true, altKey: true }],
  ["Meta Shift Tab", { ...NO_MODIFIERS, key: "Tab", shiftKey: true, metaKey: true }],
] as const) {
  test(`isModeShortcut rejects ${name}`, () => {
    assert.equal(isModeShortcut(event), false);
  });
}

for (const [stored, expected] of [
  [null, "ask"],
  ["away", "away"],
  ["ask", "ask"],
  ["demon", "ask"],
] as const) {
  test(`readMode reads a stored ${JSON.stringify(stored)} as ${expected}`, () => {
    assert.equal(readMode({ getItem: (key) => (key === MODE_STORAGE_KEY ? stored : null) }), expected);
  });
}

test("persistMode writes the choice under the mode storage key", () => {
  const written: Array<[string, string]> = [];
  persistMode("away", { setItem: (key, value) => void written.push([key, value]) });
  assert.deepEqual(written, [[MODE_STORAGE_KEY, "away"]]);
});

test("modeAccessibleName names the mode and the shortcut", () => {
  assert.equal(modeAccessibleName("ask"), "Mode: Ask first. Shift Tab switches");
  assert.equal(modeAccessibleName("away"), "Mode: Away. Shift Tab switches");
});
