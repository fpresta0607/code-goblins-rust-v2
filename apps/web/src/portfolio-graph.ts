/** Pure layout for a read-only projection of the controller's durable DAG.
 * No client state can dispatch work or satisfy a dependency. */
export interface DependencyNode {
  id: string;
  depends_on: string[];
}
export interface GraphPosition {
  id: string;
  column: number;
  row: number;
}
export interface DependencyGraph {
  positions: GraphPosition[];
  edges: { from: string; to: string }[];
  columns: number;
  rows: number;
}

export function dependencyGraph(nodes: readonly DependencyNode[]): DependencyGraph {
  if (nodes.length > 32) throw new Error("Too many portfolio nodes");
  const known = new Map(nodes.map(node => [node.id, node]));
  if (known.size !== nodes.length) throw new Error("Duplicate portfolio node");
  const depth = new Map<string, number>();
  const visiting = new Set<string>();
  const visit = (id: string): number => {
    const cached = depth.get(id);
    if (cached !== undefined) return cached;
    const node = known.get(id);
    if (!node) throw new Error("Missing portfolio dependency");
    if (visiting.has(id)) throw new Error("Cyclic portfolio dependency");
    if (new Set(node.depends_on).size !== node.depends_on.length) {
      throw new Error("Duplicate portfolio dependency");
    }
    visiting.add(id);
    const column = node.depends_on.length
      ? 1 + Math.max(...node.depends_on.map(visit))
      : 0;
    visiting.delete(id);
    depth.set(id, column);
    return column;
  };
  const counts = new Map<number, number>();
  const positions = nodes.map(node => {
    const column = visit(node.id);
    const row = counts.get(column) ?? 0;
    counts.set(column, row + 1);
    return { id: node.id, column, row };
  });
  return {
    positions,
    edges: nodes.flatMap(node => node.depends_on.map(from => ({ from, to: node.id }))),
    columns: positions.length ? 1 + Math.max(...positions.map(p => p.column)) : 0,
    rows: counts.size ? Math.max(...counts.values()) : 0,
  };
}
