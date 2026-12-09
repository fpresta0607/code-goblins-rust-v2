import test from "node:test";
import assert from "node:assert/strict";
import { windowTitle } from "./attention-model.ts";

const TITLE_CASES: readonly (readonly [number, string])[] = [
  [0, "Goblins"],
  [1, "(1) Goblins"],
  [3, "(3) Goblins"],
  [12, "(12) Goblins"],
];

for (const [count, expected] of TITLE_CASES) {
  test(`the window title with ${count} waiting reads ${JSON.stringify(expected)}`, () => {
    assert.equal(windowTitle(count), expected);
  });
}
