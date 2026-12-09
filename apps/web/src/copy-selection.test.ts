import test from "node:test";
import assert from "node:assert/strict";
import { textToCopy, type SelectionPress } from "./copy-selection.ts";

const press = (selectedBefore: string, hasSelected: boolean): SelectionPress => ({ selectedBefore, hasSelected });

const CASES: readonly { name: string; press: SelectionPress | null; after: string; isInText: boolean; expected: string | null }[] = [
  { name: "a drag that selects text copies it", press: press("", true), after: "The refresh timer", isInText: true, expected: "The refresh timer" },
  { name: "a double click that selects a word copies it, even before the selection event arrives", press: press("", false), after: "timer", isInText: true, expected: "timer" },
  { name: "a plain click with nothing selected copies nothing", press: press("", false), after: "", isInText: true, expected: null },
  { name: "a click that clears a selection copies nothing", press: press("The refresh timer", true), after: "", isInText: true, expected: null },
  { name: "a click on a button under an old selection copies nothing again", press: press("The refresh timer", false), after: "The refresh timer", isInText: true, expected: null },
  { name: "a new drag over the same words copies them again", press: press("The refresh timer", true), after: "The refresh timer", isInText: true, expected: "The refresh timer" },
  { name: "a selection of spaces copies nothing", press: press("", true), after: "  \n ", isInText: true, expected: null },
  { name: "a selection while the composer has focus copies nothing", press: press("", true), after: "A draft", isInText: false, expected: null },
  { name: "a press that began on a tile's title or in a field copies nothing", press: null, after: "Login tests", isInText: true, expected: null },
];

for (const { name, press: pressed, after, isInText, expected } of CASES) {
  test(`copy on select: ${name}`, () => {
    assert.equal(textToCopy(pressed, after, isInText), expected);
  });
}
