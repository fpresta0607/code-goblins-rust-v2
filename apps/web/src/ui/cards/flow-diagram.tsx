import { FLOW_NODE_HEIGHT, FLOW_WIDTH, type FlowNode } from "./flow-node";

type FlowDiagramProps = {
  label: string;
  nodes: readonly FlowNode[];
  links: readonly string[];
};

const PIN_SIZE = 16;
const BOTTOM_MARGIN = 6;

export function FlowDiagram({ label, nodes, links }: FlowDiagramProps) {
  const height = Math.max(...nodes.map((node) => node.y)) + FLOW_NODE_HEIGHT + BOTTOM_MARGIN;
  return (
    <svg viewBox={`0 0 ${FLOW_WIDTH} ${height}`} role="img" aria-label={label} className="h-auto w-diagram max-w-full stroke-muted">
      {links.map((path, index) => (
        <path key={index} d={path} className="fill-none" strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" />
      ))}
      {nodes.map((node, index) => (
        <g key={index}>
          <rect
            x={node.x}
            y={node.y}
            width={node.width}
            height={FLOW_NODE_HEIGHT}
            rx={8}
            className={node.isMarked ? "fill-tint stroke-waiting" : "fill-tint stroke-none"}
            strokeWidth={2}
          />
          <text x={node.x + node.width / 2} y={node.y + 27} textAnchor="middle" className="fill-text stroke-none text-sm font-medium">
            {node.label}
          </text>
          {node.pin !== undefined && (
            <>
              <rect x={node.x + node.width - PIN_SIZE / 2 - 8} y={node.y - PIN_SIZE / 2 - 2} width={PIN_SIZE} height={PIN_SIZE} className="fill-waiting stroke-none" />
              <text
                x={node.x + node.width - 8}
                y={node.y + 2}
                textAnchor="middle"
                className="fill-sunk stroke-none text-xs font-bold"
              >
                {node.pin}
              </text>
            </>
          )}
        </g>
      ))}
    </svg>
  );
}
