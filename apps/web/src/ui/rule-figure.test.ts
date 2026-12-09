import test from "node:test";
import assert from "node:assert/strict";
import { ruleFigure } from "./rule-figure.ts";

const FIGURE_CASES: readonly { name: string; count: number; previous: number | null; expected: ReturnType<typeof ruleFigure> }[] = [
  { name: "a count that went down", count: 9, previous: 11, expected: { text: "9, was 11", tone: "better" } },
  { name: "a count that slipped", count: 12, previous: 11, expected: { text: "12, was 11", tone: "slipped" } },
  { name: "a count that held", count: 6, previous: 6, expected: { text: "6", tone: "same" } },
  { name: "a rule never broken", count: 0, previous: 0, expected: { text: "none", tone: "same" } },
  { name: "a rule broken for the first time", count: 1, previous: 0, expected: { text: "1, was 0", tone: "slipped" } },
  { name: "large counts", count: 1204, previous: 2160, expected: { text: "1,204, was 2,160", tone: "better" } },
  { name: "a new rule with no count before it", count: 4, previous: null, expected: { text: "4", tone: "same" } },
  { name: "a new rule nothing breaks", count: 0, previous: null, expected: { text: "none", tone: "same" } },
];

for (const { name, count, previous, expected } of FIGURE_CASES) {
  test(`ruleFigure shows ${name}`, () => {
    assert.deepEqual(ruleFigure({ count, previous_count: previous }), expected);
  });
}
