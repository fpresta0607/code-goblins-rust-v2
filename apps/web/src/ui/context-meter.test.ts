import test from "node:test";
import assert from "node:assert/strict";
import { CONTEXTS } from "../gallery/settings-fixtures.ts";
import { contextFigures, contextRatio, contextSegments, gaugeBlocks, isNearCompaction } from "./context-meter.ts";

const [LOGIN, CHECKOUT, DEPLOY, EXPORT] = CONTEXTS;

test("contextSegments lists what fills the context in a fixed order and ends with what is free", () => {
  assert.deepEqual(
    contextSegments(LOGIN).map((segment) => [segment.label, segment.tokens, segment.isFree]),
    [
      ["Messages", 772_000, false],
      ["Tools", 47_000, false],
      ["System", 11_000, false],
      ["Skills", 10_000, false],
      ["Memory", 3_000, false],
      ["Free", 157_000, true],
    ],
  );
});

test("contextSegments sizes each segment against the whole window", () => {
  const segments = contextSegments(LOGIN);
  assert.equal(segments[0].ratio, 0.772);
  assert.ok(Math.abs(segments.reduce((sum, segment) => sum + segment.ratio, 0) - 1) < 1e-9);
});

test("contextSegments leaves out a part the agent did not report", () => {
  assert.deepEqual(contextSegments(EXPORT).map((segment) => segment.label), ["Messages", "System", "Free"]);
});

test("contextSegments shows what the parts leave unexplained as Other", () => {
  const segments = contextSegments({ ...EXPORT, used_tokens: 30_000 });
  assert.deepEqual(segments.map((segment) => [segment.label, segment.tokens]), [
    ["Messages", 6_000],
    ["System", 12_000],
    ["Other", 12_000],
    ["Free", 170_000],
  ]);
});

test("contextSegments shows nothing free once the window is overfull", () => {
  const segments = contextSegments({ ...EXPORT, used_tokens: 250_000, parts: [{ kind: "messages", tokens: 250_000 }] });
  assert.deepEqual(segments.map((segment) => [segment.label, segment.ratio]), [
    ["Messages", 1],
    ["Free", 0],
  ]);
});

test("contextRatio is the used share of the window, capped at full", () => {
  assert.equal(contextRatio(LOGIN), 0.843);
  assert.equal(contextRatio({ ...EXPORT, used_tokens: 400_000 }), 1);
});

test("isNearCompaction is true only at or past the share the agent reports", () => {
  assert.equal(isNearCompaction(LOGIN), false);
  assert.equal(isNearCompaction(DEPLOY), true);
  assert.equal(isNearCompaction(CHECKOUT), false);
  assert.equal(isNearCompaction({ ...EXPORT, used_tokens: 199_000 }), false);
});

const BLOCKS: readonly [number, number][] = [
  [0, 0],
  [0.02, 1],
  [0.31, 2],
  [0.84, 4],
  [0.95, 5],
  [1.6, 5],
];
for (const [ratio, lit] of BLOCKS) {
  test(`gaugeBlocks lights ${lit} of 5 blocks at ${ratio}`, () => assert.equal(gaugeBlocks(ratio, 5), lit));
}

test("contextFigures reads the share, the fill and when it compacts", () => {
  assert.deepEqual(contextFigures(LOGIN), { share: "84%", fill: "843K of 1M", compactsAt: "90%" });
  assert.equal(contextFigures(EXPORT).compactsAt, null);
});
