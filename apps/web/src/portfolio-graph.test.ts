import assert from "node:assert/strict";
import test from "node:test";
import { dependencyGraph } from "./portfolio-graph.ts";

test("portfolio diamond places every dependency before its dependent", () => {
  const graph = dependencyGraph([
    { id: "ship", depends_on: ["tests", "review"] },
    { id: "implement", depends_on: [] },
    { id: "review", depends_on: ["implement"] },
    { id: "tests", depends_on: ["implement"] },
    { id: "unrelated", depends_on: [] },
  ]);
  assert.equal(graph.columns, 3);
  assert.equal(graph.rows, 2);
  assert.equal(graph.edges.length, 4);
  const positions = new Map(graph.positions.map(p => [p.id, p]));
  for (const edge of graph.edges) {
    assert.ok(positions.get(edge.from)!.column < positions.get(edge.to)!.column);
  }
  assert.equal(new Set(graph.positions.map(p => `${p.column}:${p.row}`)).size, 5);
});

test("portfolio graph refuses malformed or oversized dependency records", () => {
  assert.throws(() => dependencyGraph([{ id: "a", depends_on: ["b"] }]), /Missing/);
  assert.throws(() => dependencyGraph([
    { id: "a", depends_on: ["b"] }, { id: "b", depends_on: ["a"] },
  ]), /Cyclic/);
  assert.throws(() => dependencyGraph([
    { id: "a", depends_on: [] }, { id: "a", depends_on: [] },
  ]), /Duplicate/);
  assert.throws(() => dependencyGraph([
    { id: "a", depends_on: [] }, { id: "b", depends_on: ["a", "a"] },
  ]), /Duplicate/);
  assert.throws(() => dependencyGraph(Array.from({length: 33}, (_, i) => ({ id: String(i), depends_on: [] }))), /Too many/);
  assert.deepEqual(dependencyGraph([]), { positions: [], edges: [], columns: 0, rows: 0 });
});
