import assert from "node:assert/strict";
import test from "node:test";
import { moreLinesLabel } from "./more-lines.ts";

const LABELS: readonly (readonly [number, string])[] = [
  [1, "1 more line"],
  [2, "2 more lines"],
  [11, "11 more lines"],
];

for (const [count, label] of LABELS) {
  test(`${count} hidden reads as ${label}`, () => {
    assert.equal(moreLinesLabel(count), label);
  });
}
