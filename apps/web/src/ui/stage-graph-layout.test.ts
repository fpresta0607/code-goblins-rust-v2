import test from "node:test";
import assert from "node:assert/strict";
import { graphLayout } from "./stage-graph-layout.ts";

const stage = (id: string, isReached = false) => ({ id, isReached });
const nodes = (rows: Parameters<typeof graphLayout>[0]) => graphLayout(rows).nodes.map(({ stage: { id }, rank, lane, isAlone, before, after }) => ({ id, rank, lane, isAlone, before, after }));
const gaps = (rows: Parameters<typeof graphLayout>[0]) => graphLayout(rows).gaps;

test("no stages lay out as an empty graph", () => {
  assert.deepEqual(graphLayout([]), { ranks: 0, lanes: 0, nodes: [], gaps: [] });
});

test("stages in a row are joined by one line from each stage to the next", () => {
  const rows = [[stage("plan", true)], [stage("build", true)], [stage("test")]];
  assert.deepEqual(graphLayout(rows).ranks, 3);
  assert.deepEqual(graphLayout(rows).lanes, 1);
  assert.deepEqual(nodes(rows), [
    { id: "plan", rank: 0, lane: 0, isAlone: true, before: null, after: true },
    { id: "build", rank: 1, lane: 0, isAlone: true, before: true, after: false },
    { id: "test", rank: 2, lane: 0, isAlone: true, before: false, after: null },
  ]);
  assert.deepEqual(gaps(rows), [
    { gap: 0, lane: 0, before: true, after: true, up: null, down: null },
    { gap: 1, lane: 0, before: false, after: false, up: null, down: null },
  ]);
});

test("the line branches where stages run together and joins again after them", () => {
  const rows = [[stage("build", true)], [stage("review", true), stage("test")], [stage("merge")]];
  const layout = graphLayout(rows);
  assert.equal(layout.lanes, 2);
  assert.deepEqual(nodes(rows), [
    { id: "build", rank: 0, lane: 0, isAlone: true, before: null, after: true },
    { id: "review", rank: 1, lane: 0, isAlone: false, before: true, after: false },
    { id: "test", rank: 1, lane: 1, isAlone: false, before: false, after: false },
    { id: "merge", rank: 2, lane: 0, isAlone: true, before: false, after: null },
  ]);
  assert.deepEqual(layout.gaps, [
    { gap: 0, lane: 0, before: true, after: true, up: null, down: false },
    { gap: 0, lane: 1, before: null, after: false, up: false, down: null },
    { gap: 1, lane: 0, before: false, after: false, up: null, down: false },
    { gap: 1, lane: 1, before: false, after: null, up: false, down: null },
  ]);
});

test("the branch to a stage the work has reached is drawn reached all the way", () => {
  const rows = [[stage("build", true)], [stage("review"), stage("test", true)]];
  assert.deepEqual(gaps(rows), [
    { gap: 0, lane: 0, before: true, after: false, up: null, down: true },
    { gap: 0, lane: 1, before: null, after: true, up: true, down: null },
  ]);
});

test("three stages that run together branch across three lanes", () => {
  const rows = [[stage("a", true)], [stage("b", true), stage("c", true), stage("d", true)]];
  assert.deepEqual(
    gaps(rows).map(({ lane, up, down }) => [lane, up, down]),
    [
      [0, null, true],
      [1, true, true],
      [2, true, null],
    ],
  );
});
