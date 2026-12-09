import test from "node:test";
import assert from "node:assert/strict";
import { pagerKeyTarget, pagerTarget, pagerText } from "./card-pager.ts";

test("pagerText counts from one", () => {
  assert.equal(pagerText(0, 4), "1 of 4");
  assert.equal(pagerText(3, 4), "4 of 4");
});

test("pagerTarget steps within the stack", () => {
  assert.equal(pagerTarget(1, 4, 1), 2);
  assert.equal(pagerTarget(1, 4, -1), 0);
});

test("pagerTarget stops at both ends", () => {
  assert.equal(pagerTarget(0, 4, -1), 0);
  assert.equal(pagerTarget(3, 4, 1), 3);
});

const PLAIN = { altKey: false, ctrlKey: false, metaKey: false };
const KEY_CASES: readonly { name: string; key: string; index: number; expected: number | null; modifier?: "altKey" | "ctrlKey" | "metaKey" }[] = [
  { name: "Right moves to the next card", key: "ArrowRight", index: 1, expected: 2 },
  { name: "Left moves to the previous card", key: "ArrowLeft", index: 1, expected: 0 },
  { name: "Right stays on the last card", key: "ArrowRight", index: 3, expected: 3 },
  { name: "Left stays on the first card", key: "ArrowLeft", index: 0, expected: 0 },
  { name: "a number goes to that card", key: "3", index: 0, expected: 2 },
  { name: "1 goes to the first card", key: "1", index: 3, expected: 0 },
  { name: "a number past the stack does nothing", key: "5", index: 0, expected: null },
  { name: "0 does nothing", key: "0", index: 0, expected: null },
  { name: "another key does nothing", key: "a", index: 0, expected: null },
  { name: "Alt with a number does nothing", key: "2", index: 0, expected: null, modifier: "altKey" },
  { name: "Ctrl with an arrow does nothing", key: "ArrowRight", index: 0, expected: null, modifier: "ctrlKey" },
  { name: "Meta with a number does nothing", key: "2", index: 0, expected: null, modifier: "metaKey" },
];

for (const { name, key, index, expected, modifier } of KEY_CASES) {
  test(`pagerKeyTarget: ${name}`, () => {
    assert.equal(pagerKeyTarget({ ...PLAIN, ...(modifier ? { [modifier]: true } : {}), key }, index, 4), expected);
  });
}
