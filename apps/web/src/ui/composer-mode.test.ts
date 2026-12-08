import test from "node:test";
import assert from "node:assert/strict";
import { isModeShortcut, modeAccessibleName, nextMode } from "./composer-mode.ts";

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

test("modeAccessibleName names the mode and the shortcut", () => {
  assert.equal(modeAccessibleName("ask"), "Mode: Ask first. Shift Tab switches");
  assert.equal(modeAccessibleName("away"), "Mode: Away. Shift Tab switches");
});
