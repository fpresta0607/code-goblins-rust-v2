import test from "node:test";
import assert from "node:assert/strict";
import { DIAGRAM_WIDTH, diagramFlow } from "./diagram-flow.ts";
import { FLOW_NODE_HEIGHT } from "../ui/stream/flow-node.ts";
import type { Widget } from "../visual-schema.ts";

type Diagram = Extract<Widget, { kind: "diagram" }>;

const diagram = (nodes: Diagram["nodes"], edges: Diagram["edges"] = []): Diagram => ({ version: 1, kind: "diagram", title: "Map", nodes, edges });

test("nodes keep the goblin's order left to right and sit inside the drawing", () => {
  const { nodes } = diagramFlow(diagram([
    { id: "web", label: "Web", x: 0, y: 40 },
    { id: "engine", label: "Engine", x: 50, y: 40 },
    { id: "store", label: "Store", x: 100, y: 40 },
  ]));
  assert.deepEqual(nodes.map((node) => node.label), ["Web", "Engine", "Store"]);
  assert.ok(nodes[0].x < nodes[1].x && nodes[1].x < nodes[2].x);
  for (const node of nodes) assert.ok(node.x >= 0 && node.x + node.width <= DIAGRAM_WIDTH, node.label);
  assert.equal(new Set(nodes.map((node) => node.y)).size, 1, "one row of y is one row of nodes");
});

test("each distinct height is its own row, so nodes on different rows never overlap", () => {
  const { nodes } = diagramFlow(diagram([
    { id: "a", label: "Client", x: 20, y: 0 },
    { id: "b", label: "Queue", x: 20, y: 5 },
    { id: "c", label: "Worker", x: 20, y: 100 },
  ]));
  const [first, second, third] = nodes.map((node) => node.y);
  assert.ok(second >= first + FLOW_NODE_HEIGHT && third >= second + FLOW_NODE_HEIGHT);
});

test("a longer label makes a wider node, within bounds", () => {
  const { nodes } = diagramFlow(diagram([
    { id: "a", label: "UI", x: 0, y: 0 },
    { id: "b", label: "A very long service name that keeps going", x: 100, y: 0 },
  ]));
  assert.ok(nodes[1].width > nodes[0].width);
  assert.ok(nodes[1].width <= DIAGRAM_WIDTH / 2);
});

test("an edge is a line between the two boxes with an arrowhead at the target", () => {
  const { links } = diagramFlow(diagram([
    { id: "a", label: "Web", x: 0, y: 0 },
    { id: "b", label: "Engine", x: 100, y: 0 },
  ], [{ from: "a", to: "b" }]));
  assert.equal(links.length, 1);
  assert.match(links[0], /^M[\d.]+ [\d.]+L[\d.]+ [\d.]+M[\d.]+ [\d.]+L[\d.]+ [\d.]+L[\d.]+ [\d.]+$/);
});

test("a diagram with no edges draws no lines", () => {
  assert.deepEqual(diagramFlow(diagram([{ id: "a", label: "Alone", x: 50, y: 50 }])).links, []);
});
