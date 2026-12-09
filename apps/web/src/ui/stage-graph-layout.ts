export type GraphStage = { id: string; isReached?: boolean };

export type NodeCell<Stage extends GraphStage> = {
  stage: Stage;
  rank: number;
  lane: number;
  isAlone: boolean;
  before: boolean | null;
  after: boolean | null;
};

export type GapCell = {
  gap: number;
  lane: number;
  before: boolean | null;
  after: boolean | null;
  up: boolean | null;
  down: boolean | null;
};

export type GraphLayout<Stage extends GraphStage> = { ranks: number; lanes: number; nodes: NodeCell<Stage>[]; gaps: GapCell[] };

const isReached = (stage: GraphStage | undefined) => stage?.isReached === true;

export function graphLayout<Stage extends GraphStage>(rows: readonly (readonly Stage[])[]): GraphLayout<Stage> {
  const nodes = rows.flatMap((row, rank) =>
    row.map((stage, lane) => ({
      stage,
      rank,
      lane,
      isAlone: row.length === 1,
      before: rank > 0 ? isReached(stage) && rows[rank - 1].some(isReached) : null,
      after: rank < rows.length - 1 ? isReached(stage) && rows[rank + 1].some(isReached) : null,
    })),
  );
  const gaps = rows.slice(0, -1).flatMap((from, gap) => {
    const to = rows[gap + 1];
    const lastLane = Math.max(from.length, to.length) - 1;
    const reachedLanes = (row: readonly Stage[]) => row.flatMap((stage, lane) => (isReached(stage) ? [lane] : []));
    const fromLanes = reachedLanes(from);
    const toLanes = reachedLanes(to);
    const spans = (upper: number) => fromLanes.some((a) => toLanes.some((b) => Math.min(a, b) <= upper && Math.max(a, b) > upper));
    return Array.from({ length: lastLane + 1 }, (_, lane) => ({
      gap,
      lane,
      before: lane < from.length ? isReached(from[lane]) && toLanes.length > 0 : null,
      after: lane < to.length ? isReached(to[lane]) && fromLanes.length > 0 : null,
      up: lane > 0 ? spans(lane - 1) : null,
      down: lane < lastLane ? spans(lane) : null,
    }));
  });
  return { ranks: rows.length, lanes: Math.max(0, ...rows.map((row) => row.length)), nodes, gaps };
}
