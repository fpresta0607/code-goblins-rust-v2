import test from "node:test";
import assert from "node:assert/strict";
import { isModeShortcut, MODE_WORDS, modeAccessibleName, type ComposerMode } from "./composer-mode.ts";

const NO_MODIFIERS = { shiftKey: false, ctrlKey: false, altKey: false, metaKey: false };
const MAX_LABEL_WORDS = 2;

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

const NAMES: readonly (readonly [ComposerMode, string, string])[] = [
  ["checking", "Checking", "Mode: checking"],
  ["ask", "Ask first", "Mode: Ask first. Shift Tab switches"],
  ["away", "Away", "Mode: Away. Shift Tab switches"],
  ["saving", "Saving report", "Mode: Away is saving its report"],
  ["unreadable", "Reset Away", "Away cannot be read: reset Away"],
  ["unknown", "Unknown", "Mode: unknown"],
];

for (const [mode, word, name] of NAMES) {
  test(`the ${mode} mode reads ${JSON.stringify(word)} and is named ${JSON.stringify(name)}`, () => {
    assert.equal(MODE_WORDS[mode], word);
    assert.equal(modeAccessibleName(mode), name);
    assert.ok(word.split(" ").length <= MAX_LABEL_WORDS);
  });
}

test("no mode that is not read from the engine reads as Ask first", () => {
  for (const mode of ["checking", "saving", "unreadable", "unknown"] as const) assert.notEqual(MODE_WORDS[mode], MODE_WORDS.ask);
});
