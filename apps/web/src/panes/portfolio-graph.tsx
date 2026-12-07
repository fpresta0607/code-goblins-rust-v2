import type { PortfolioNode } from "../workspace-api";
import { dependencyGraph } from "../portfolio-graph";

const CARD_W = 160, CARD_H = 66, COL_W = 206, ROW_H = 94, PAD = 12;

export function PortfolioGraph({ nodes, connected, open }: {
  nodes: PortfolioNode[];
  connected: boolean;
  open: (node: PortfolioNode) => void;
}) {
  let graph;
  try { graph = dependencyGraph(nodes); }
  catch { return <p className="muted small">Dependency diagram unavailable. See recorded nodes below.</p>; }
  if (!graph.positions.length) return null;
  const width = graph.columns * COL_W - (COL_W - CARD_W) + PAD * 2;
  const height = graph.rows * ROW_H - (ROW_H - CARD_H) + PAD * 2;
  const positions = new Map(graph.positions.map(p => [p.id, { x: p.column * COL_W + PAD, y: p.row * ROW_H + PAD }]));
  return <div className="portfolio-graph-scroll" aria-label="Portfolio dependency graph">
    <div className="muted small">{connected ? "Recorded dependencies" : "Last recorded dependencies · disconnected"}</div>
    <div className="portfolio-graph" style={{ width, height }}>
      <svg width={width} height={height} aria-hidden="true" className="portfolio-graph-edges">
        {graph.edges.map(edge => {
          const from = positions.get(edge.from)!, to = positions.get(edge.to)!;
          const x1 = from.x + CARD_W, y1 = from.y + CARD_H / 2;
          const x2 = to.x, y2 = to.y + CARD_H / 2;
          const middle = (x1 + x2) / 2;
          return <g key={JSON.stringify([edge.from, edge.to])}>
            <path d={`M ${x1} ${y1} H ${middle} V ${y2} H ${x2 - 6}`} />
            <path d={`M ${x2 - 10} ${y2 - 4} L ${x2 - 4} ${y2} L ${x2 - 10} ${y2 + 4}`} />
          </g>;
        })}
      </svg>
      {nodes.map(node => {
        const point = positions.get(node.id)!;
        const state = node.task_state || node.phase;
        return <button type="button" className="portfolio-graph-node" key={node.id}
          style={{left: point.x, top: point.y, width: CARD_W, height: CARD_H}}
          disabled={node.phase !== "linked"}
          title={`${node.title} · ${state}${node.reason ? ` · ${node.reason}` : ""}`}
          aria-label={`${node.title}, ${state}${node.depends_on.length ? `, depends on ${node.depends_on.join(", ")}` : ""}`}
          onClick={() => open(node)}>
          <strong>{node.title}</strong><span>{state.replaceAll("_", " ")}</span>
        </button>;
      })}
    </div>
  </div>;
}
