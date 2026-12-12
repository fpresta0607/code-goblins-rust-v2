import { FLOW_NODE_HEIGHT, FLOW_WIDTH, type FlowNode } from "./flow-node";

type FlowDiagramProps = {
  label: string;
  nodes: readonly FlowNode[];
  links: readonly string[];
};

const BOTTOM_MARGIN = 6;

export function FlowDiagram({ label, nodes, links }: FlowDiagramProps) {
  const height = Math.max(...nodes.map((node) => node.y)) + FLOW_NODE_HEIGHT + BOTTOM_MARGIN;
  return (
    <div data-horizontal-scroll="diagram" className="max-w-full overflow-x-auto">
      <svg viewBox={`0 0 ${FLOW_WIDTH} ${height}`} role="img" aria-label={label} className="block h-auto w-diagram max-w-full min-w-diagram-min stroke-muted">
        {links.map((path, index) => (
          <path key={index} d={path} className="fill-none" strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" />
        ))}
        {nodes.map((node, index) => (
          <g key={index}>
            <rect x={node.x} y={node.y} width={node.width} height={FLOW_NODE_HEIGHT} rx={8} className="fill-tint stroke-none" />
            <text x={node.x + node.width / 2} y={node.y + 27} textAnchor="middle" className="fill-text stroke-none text-sm font-medium">
              {node.label}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}
