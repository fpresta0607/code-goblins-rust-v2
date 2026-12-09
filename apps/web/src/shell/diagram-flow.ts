import { FLOW_NODE_HEIGHT, FLOW_WIDTH, type FlowNode } from "../ui/stream/flow-node.ts";
import type { Widget } from "../visual-schema.ts";

type DiagramWidget = Extract<Widget, { kind: "diagram" }>;
type Box = { centerX: number; centerY: number; width: number };

export const DIAGRAM_WIDTH = FLOW_WIDTH;
const MARGIN = 8;
const ROW_PITCH = FLOW_NODE_HEIGHT + 32;
const LABEL_CHARACTER_WIDTH = 8;
const LABEL_PADDING = 24;
const MIN_NODE_WIDTH = 72;
const MAX_NODE_WIDTH = DIAGRAM_WIDTH / 2;
const ARROW_LENGTH = 7;
const ARROW_SPREAD = 4;

const rounded = (value: number) => Math.round(value * 10) / 10;

function nodeWidth(label: string): number {
  return Math.min(MAX_NODE_WIDTH, Math.max(MIN_NODE_WIDTH, label.length * LABEL_CHARACTER_WIDTH + LABEL_PADDING));
}

function exitFraction(box: Box, deltaX: number, deltaY: number): number {
  const across = deltaX === 0 ? Infinity : box.width / 2 / Math.abs(deltaX);
  const down = deltaY === 0 ? Infinity : FLOW_NODE_HEIGHT / 2 / Math.abs(deltaY);
  return Math.min(across, down);
}

function link(from: Box, to: Box): string | null {
  const deltaX = to.centerX - from.centerX;
  const deltaY = to.centerY - from.centerY;
  const start = exitFraction(from, deltaX, deltaY);
  const end = 1 - exitFraction(to, deltaX, deltaY);
  const length = Math.hypot(deltaX, deltaY);
  if (end <= start || length === 0) return null;
  const [unitX, unitY] = [deltaX / length, deltaY / length];
  const [tipX, tipY] = [from.centerX + deltaX * end, from.centerY + deltaY * end];
  const [baseX, baseY] = [tipX - unitX * ARROW_LENGTH, tipY - unitY * ARROW_LENGTH];
  const point = (x: number, y: number) => `${rounded(x)} ${rounded(y)}`;
  return [
    `M${point(from.centerX + deltaX * start, from.centerY + deltaY * start)}`,
    `L${point(tipX, tipY)}`,
    `M${point(baseX - unitY * ARROW_SPREAD, baseY + unitX * ARROW_SPREAD)}`,
    `L${point(tipX, tipY)}`,
    `L${point(baseX + unitY * ARROW_SPREAD, baseY - unitX * ARROW_SPREAD)}`,
  ].join("");
}

export function diagramFlow(widget: DiagramWidget): { nodes: FlowNode[]; links: string[] } {
  const xs = widget.nodes.map((node) => node.x);
  const [leftmost, rightmost] = [Math.min(...xs), Math.max(...xs)];
  const rows = [...new Set(widget.nodes.map((node) => node.y))].sort((a, b) => a - b);
  const widest = Math.max(...widget.nodes.map((node) => nodeWidth(node.label)));
  const placed = widget.nodes.map((node) => {
    const across = rightmost === leftmost ? 0.5 : (node.x - leftmost) / (rightmost - leftmost);
    const box: Box = {
      centerX: MARGIN + widest / 2 + across * (DIAGRAM_WIDTH - 2 * MARGIN - widest),
      centerY: MARGIN + FLOW_NODE_HEIGHT / 2 + rows.indexOf(node.y) * ROW_PITCH,
      width: nodeWidth(node.label),
    };
    return { node, box };
  });
  const boxes = new Map(placed.map(({ node, box }) => [node.id, box]));
  const nodes = placed.map(({ node, box }) => ({ label: node.label, x: rounded(box.centerX - box.width / 2), y: rounded(box.centerY - FLOW_NODE_HEIGHT / 2), width: box.width }));
  const links = widget.edges.flatMap((edge) => {
    const [from, to] = [boxes.get(edge.from), boxes.get(edge.to)];
    const path = from && to ? link(from, to) : null;
    return path ? [path] : [];
  });
  return { nodes, links };
}
